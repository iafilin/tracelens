use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_char, CStr};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub type State = BTreeMap<String, Value>;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Location {
    pub frame: u64,
    pub file: String,
    pub line: u32,
    pub function: String,
    pub opcode: String,
    pub offset: u32,
    #[serde(default)]
    pub branch: bool,
    #[serde(default)]
    pub context: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Change {
    pub path: String,
    pub before: Option<Value>,
    pub after: Option<Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    pub id: usize,
    pub location: Location,
    pub changes: Vec<Change>,
    pub stack: Vec<Location>,
    pub next: Option<Location>,
    pub kind: String,
    #[serde(default)]
    pub active_scopes: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct History {
    pub existed_at_start: bool,
    pub created: Option<usize>,
    pub last: Option<usize>,
    pub events: Vec<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Trace {
    pub version: u32,
    pub id: String,
    pub label: String,
    pub status: String,
    pub warnings: Vec<String>,
    pub initial: State,
    pub final_state: State,
    pub events: Vec<Event>,
    pub history: BTreeMap<String, History>,
    pub sources: BTreeMap<String, String>,
    pub scenario: Option<String>,
    pub parent: Option<String>,
    pub input: Value,
    pub result: Value,
    #[serde(default)]
    pub active_scopes: Vec<String>,
}

#[derive(Deserialize)]
struct Snapshot {
    location: Location,
    stack: Vec<Location>,
    scopes: Vec<String>,
    state: State,
    #[serde(default)]
    limited: bool,
}

struct Recorder {
    trace: Trace,
    previous: Option<Location>,
    stack: Vec<Location>,
    directory: PathBuf,
    max_events: usize,
    max_bytes: usize,
    bytes: usize,
    stopped: bool,
    attempted_sources: BTreeSet<String>,
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn new_id() -> String {
    format!(
        "{:x}-{:x}-{:x}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() < 100 && id.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-')
}

pub fn directory() -> PathBuf {
    std::env::var_os("TRACELENS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".tracelens"))
}

pub fn private_directory(path: &Path) -> Result<(), String> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path).map_err(|e| e.to_string())
}

pub fn atomic_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let parent = path.parent().ok_or("Missing parent directory")?;
    private_directory(parent)?;
    let temp = parent.join(format!(".{}.tmp", new_id()));
    let result = (|| {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp).map_err(|e| e.to_string())?;
        serde_json::to_writer(&mut file, value).map_err(|e| e.to_string())?;
        file.flush().map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        fs::rename(&temp, path).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

pub fn read_trace(dir: &Path, id: &str) -> Result<Trace, String> {
    if !valid_id(id) {
        return Err("Invalid trace ID".into());
    }
    let bytes = fs::read(dir.join(format!("{id}.json"))).map_err(|e| e.to_string())?;
    let trace: Trace = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if trace.version != 1 {
        return Err("Unsupported trace version".into());
    }
    Ok(trace)
}

pub fn diff(before: &State, after: &State) -> Vec<Change> {
    before
        .keys()
        .chain(after.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|key| before.get(*key) != after.get(*key))
        .map(|key| Change {
            path: key.clone(),
            before: before.get(key).cloned(),
            after: after.get(key).cloned(),
        })
        .collect()
}

impl Recorder {
    fn new(label: String) -> Self {
        Self {
            trace: Trace {
                version: 1,
                id: new_id(),
                label: label.chars().take(200).collect(),
                status: "recording".into(),
                warnings: vec![],
                initial: State::new(),
                final_state: State::new(),
                events: vec![],
                history: BTreeMap::new(),
                sources: BTreeMap::new(),
                scenario: std::env::var("TRACELENS_SCENARIO").ok(),
                parent: std::env::var("TRACELENS_PARENT").ok(),
                input: json!(null),
                result: json!(null),
                active_scopes: vec![],
            },
            previous: None,
            stack: vec![],
            directory: directory(),
            max_events: env_limit("TRACELENS_MAX_EVENTS", 20000),
            max_bytes: env_limit("TRACELENS_MAX_BYTES", 32 * 1024 * 1024).max(4096),
            bytes: 0,
            stopped: false,
            attempted_sources: BTreeSet::new(),
        }
    }

    fn warn(&mut self, reason: &str) {
        if !self.trace.warnings.iter().any(|s| s == reason) {
            self.trace.warnings.push(reason.into());
        }
    }

    fn snapshot(&mut self, snapshot: Snapshot) {
        if self.stopped {
            return;
        }
        if snapshot.limited {
            self.warn("Value depth, size or type limits reached");
        }
        let scopes: BTreeSet<&str> = snapshot.scopes.iter().map(String::as_str).collect();
        let in_scope = |path: &str| {
            let mut separators = path.match_indices('/');
            let end = separators.nth(2).map(|(index, _)| index + 1);
            end.is_some_and(|end| scopes.contains(&path[..end]))
        };
        let mut changes = Vec::new();
        for (path, value) in &snapshot.state {
            if self.trace.final_state.get(path) != Some(value) {
                changes.push(Change {
                    path: path.clone(),
                    before: self.trace.final_state.get(path).cloned(),
                    after: Some(value.clone()),
                });
            }
        }
        for (path, value) in &self.trace.final_state {
            if in_scope(path) && !snapshot.state.contains_key(path) {
                changes.push(Change {
                    path: path.clone(),
                    before: Some(value.clone()),
                    after: None,
                });
            }
        }
        changes.sort_by(|a, b| a.path.cmp(&b.path));
        if self.previous.is_none() && self.trace.events.is_empty() && self.trace.initial.is_empty()
        {
            let initial_bytes = serde_json::to_vec(&snapshot.state)
                .map(|v| v.len())
                .unwrap_or(self.max_bytes);
            if initial_bytes.saturating_mul(2) > self.max_bytes {
                self.warn("Initial state exceeds the recording budget");
                self.stopped = true;
                return;
            }
            self.bytes += initial_bytes.saturating_mul(2);
            self.trace.initial = snapshot.state.clone();
            for (key, value) in &snapshot.state {
                self.trace.history.insert(
                    key.clone(),
                    History {
                        existed_at_start: value["type"] != "uninitialized",
                        ..History::default()
                    },
                );
            }
        }
        if let Some(location) = self.previous.take() {
            if !changes.is_empty()
                || location.branch
                || is_call(&location.opcode)
                || location.opcode == "RETURN"
                || location.opcode == "THROW"
            {
                let event = Event {
                    id: self.trace.events.len(),
                    location: location.clone(),
                    changes: changes.clone(),
                    stack: self.stack.clone(),
                    active_scopes: snapshot.scopes.clone(),
                    next: Some(snapshot.location.clone()),
                    kind: if location.branch {
                        "branch"
                    } else if is_call(&location.opcode) {
                        "call"
                    } else {
                        "mutation"
                    }
                    .into(),
                };
                let bytes = serde_json::to_vec(&event)
                    .map(|v| v.len())
                    .unwrap_or(self.max_bytes);
                if self.trace.events.len() >= self.max_events
                    || self.bytes.saturating_add(bytes) > self.max_bytes
                {
                    self.warn("Recording limit reached; final state is the last recorded state");
                    self.stopped = true;
                    return;
                }
                self.bytes += bytes;
                for change in &event.changes {
                    let entry = self.trace.history.entry(change.path.clone()).or_default();
                    if entry.created.is_none()
                        && !entry.existed_at_start
                        && change
                            .after
                            .as_ref()
                            .is_some_and(|v| v["type"] != "uninitialized")
                    {
                        entry.created = Some(event.id);
                    }
                    entry.last = Some(event.id);
                    entry.events.push(event.id);
                }
                self.trace.events.push(event);
            }
        }
        self.trace.active_scopes = snapshot.scopes;
        for change in changes {
            match change.after {
                Some(value) => {
                    self.trace.final_state.insert(change.path, value);
                }
                None => {
                    self.trace.final_state.remove(&change.path);
                }
            }
        }
        self.stack = snapshot.stack;
        self.capture_source(&snapshot.location.file);
        self.previous = Some(snapshot.location);
    }

    fn capture_source(&mut self, file: &str) {
        if file.is_empty() || !self.attempted_sources.insert(file.into()) {
            return;
        }
        if let Ok(meta) = fs::metadata(file) {
            if meta.len() <= 256 * 1024 && self.bytes + meta.len() as usize <= self.max_bytes {
                if let Ok(source) = fs::read_to_string(file) {
                    self.bytes += source.len();
                    self.trace.sources.insert(file.into(), source);
                    return;
                }
            }
        }
        self.warn("Some source files are unavailable or exceed the source budget");
    }

    fn finish(mut self, complete: bool) -> Result<String, String> {
        self.trace.status = if complete && self.trace.warnings.is_empty() {
            "complete"
        } else {
            "incomplete"
        }
        .into();
        if !complete {
            self.warn("PHP terminated before tracelens_finish");
        }
        if serde_json::to_vec(&self.trace)
            .map_err(|e| e.to_string())?
            .len()
            > self.max_bytes
        {
            self.warn("Serialized recording budget reached; retained a complete event prefix");
            self.trace.status = "incomplete".into();
            while !self.trace.events.is_empty()
                && serde_json::to_vec(&self.trace)
                    .map_err(|e| e.to_string())?
                    .len()
                    > self.max_bytes
            {
                self.trace.events.truncate(self.trace.events.len() * 3 / 4);
                self.trace.final_state = self.trace.initial.clone();
                self.trace.history.clear();
                for (path, value) in &self.trace.initial {
                    self.trace.history.insert(
                        path.clone(),
                        History {
                            existed_at_start: value["type"] != "uninitialized",
                            ..History::default()
                        },
                    );
                }
                for event in &self.trace.events {
                    for change in &event.changes {
                        let entry = self.trace.history.entry(change.path.clone()).or_default();
                        if entry.created.is_none()
                            && !entry.existed_at_start
                            && change
                                .after
                                .as_ref()
                                .is_some_and(|v| v["type"] != "uninitialized")
                        {
                            entry.created = Some(event.id);
                        }
                        entry.last = Some(event.id);
                        entry.events.push(event.id);
                        if let Some(value) = &change.after {
                            self.trace
                                .final_state
                                .insert(change.path.clone(), value.clone());
                        } else {
                            self.trace.final_state.remove(&change.path);
                        }
                    }
                }
                self.trace.active_scopes = self
                    .trace
                    .events
                    .last()
                    .map(|event| event.active_scopes.clone())
                    .unwrap_or_default();
            }
            if serde_json::to_vec(&self.trace)
                .map_err(|e| e.to_string())?
                .len()
                > self.max_bytes
            {
                self.trace.sources.clear();
                self.warn("Source text omitted to fit the recording budget");
            }
            if serde_json::to_vec(&self.trace)
                .map_err(|e| e.to_string())?
                .len()
                > self.max_bytes
            {
                self.trace.initial.clear();
                self.trace.final_state.clear();
                self.trace.history.clear();
                self.trace.active_scopes.clear();
                self.warn("Initial state omitted to fit the recording budget");
            }
        }
        let id = self.trace.id.clone();
        atomic_json(&self.directory.join(format!("{id}.json")), &self.trace)?;
        Ok(id)
    }
}

fn env_limit(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|v| *v > 0)
        .unwrap_or(default)
}

fn is_call(op: &str) -> bool {
    op.contains("CALL")
}

thread_local! {
    static RECORDER: std::cell::RefCell<Option<Recorder>> = const { std::cell::RefCell::new(None) };
    static LAST_ID: std::cell::RefCell<std::ffi::CString> = std::cell::RefCell::new(std::ffi::CString::default());
}

fn ffi_guard<T: Default>(call: impl FnOnce() -> T) -> T {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(call)).unwrap_or_default()
}

unsafe fn string(pointer: *const c_char) -> String {
    if pointer.is_null() {
        String::new()
    } else {
        CStr::from_ptr(pointer).to_string_lossy().into_owned()
    }
}

/// # Safety
/// label must be null or a valid NUL-terminated string for this call.
#[no_mangle]
pub unsafe extern "C" fn tl_start(label: *const c_char) -> *const c_char {
    ffi_guard(|| {
        RECORDER.with(|cell| {
            let mut slot = cell.borrow_mut();
            if slot.is_some() {
                return std::ptr::null();
            }
            let recorder = Recorder::new(string(label));
            let id = recorder.trace.id.clone();
            *slot = Some(recorder);
            LAST_ID.with(|last| {
                *last.borrow_mut() = std::ffi::CString::new(id).unwrap();
                last.borrow().as_ptr()
            })
        })
    })
}

#[no_mangle]
pub extern "C" fn tl_should_capture() -> bool {
    ffi_guard(|| {
        RECORDER.with(|cell| {
            cell.borrow()
                .as_ref()
                .is_some_and(|recorder| !recorder.stopped)
        })
    })
}

/// # Safety
/// bytes must point to len readable bytes for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn tl_snapshot(bytes: *const c_char, len: usize) {
    ffi_guard(|| {
        let data = std::slice::from_raw_parts(bytes as *const u8, len);
        RECORDER.with(|cell| {
            if let Some(recorder) = cell.borrow_mut().as_mut() {
                match serde_json::from_slice(data) {
                    Ok(snapshot) => recorder.snapshot(snapshot),
                    Err(_) => recorder.warn("Snapshot serialization failed"),
                }
            }
        })
    });
}

/// # Safety
/// reason must be null or a valid NUL-terminated string for this call.
#[no_mangle]
pub unsafe extern "C" fn tl_warning(reason: *const c_char) {
    ffi_guard(|| {
        RECORDER.with(|cell| {
            if let Some(recorder) = cell.borrow_mut().as_mut() {
                recorder.warn(&string(reason));
            }
        })
    });
}

#[no_mangle]
pub extern "C" fn tl_clear_pending() {
    ffi_guard(|| {
        RECORDER.with(|cell| {
            if let Some(recorder) = cell.borrow_mut().as_mut() {
                recorder.previous = None;
            }
        })
    });
}

#[no_mangle]
pub extern "C" fn tl_end(complete: bool) -> *const c_char {
    ffi_guard(|| {
        RECORDER.with(|cell| {
            let Some(recorder) = cell.borrow_mut().take() else {
                return std::ptr::null();
            };
            match recorder.finish(complete) {
                Ok(id) => LAST_ID.with(|last| {
                    *last.borrow_mut() = std::ffi::CString::new(id).unwrap();
                    last.borrow().as_ptr()
                }),
                Err(error) => {
                    eprintln!("TraceLens: {error}");
                    std::ptr::null()
                }
            }
        })
    })
}

fn normalized(trace: &Trace) -> Trace {
    let mut frames = BTreeMap::new();
    let mut occurrences = BTreeMap::new();
    for event in &trace.events {
        for frame in event.stack.iter().rev() {
            if frames.contains_key(&frame.frame) {
                continue;
            }
            let signature = format!("{}:{}:{}", frame.context, frame.file, frame.function);
            let occurrence = occurrences.entry(signature.clone()).or_insert(0usize);
            frames.insert(
                frame.frame,
                format!("{}@{}", signature.replace('/', "~1"), occurrence),
            );
            *occurrence += 1;
        }
    }
    let frame_path = |path: &str| {
        let segments: Vec<_> = path.splitn(3, '/').collect();
        if segments.len() == 3 && segments[0] == "frames" {
            if let Some(name) = segments[1]
                .parse::<u64>()
                .ok()
                .and_then(|id| frames.get(&id))
            {
                return format!("frames/{name}/{}", segments[2]);
            }
        }
        path.to_owned()
    };
    let mut objects = BTreeMap::new();
    let mut references = BTreeMap::new();
    let mut births = BTreeMap::new();
    let values = trace
        .initial
        .iter()
        .chain(trace.events.iter().flat_map(|e| {
            e.changes
                .iter()
                .filter_map(|c| c.after.as_ref().map(|v| (&c.path, v)))
        }));
    for (path, value) in values {
        let path = frame_path(path);
        if value["type"] == "object" {
            if let Some(id) = value["id"].as_u64() {
                objects.entry(id).or_insert_with(|| {
                    let occurrence = births.entry(path.clone()).or_insert(0usize);
                    let name = format!("{path}@{occurrence}");
                    *occurrence += 1;
                    name
                });
            }
        }
        if let Some(id) = value["reference"].as_u64() {
            references.entry(id).or_insert_with(|| path.clone());
        }
    }
    let path_name = |path: &str| {
        let segments: Vec<_> = path.splitn(3, '/').collect();
        if segments.len() == 3 && segments[0] == "objects" {
            if let Some(name) = segments[1]
                .parse::<u64>()
                .ok()
                .and_then(|id| objects.get(&id))
            {
                return format!("objects/{}/{}", name.replace('/', "~1"), segments[2]);
            }
        }
        frame_path(path)
    };
    let value_name = |value: &Value| {
        let mut value = value.clone();
        if value["type"] == "object" {
            if let Some(name) = value["id"].as_u64().and_then(|id| objects.get(&id)) {
                value["id"] = json!(name);
            }
        }
        if let Some(name) = value["reference"]
            .as_u64()
            .and_then(|id| references.get(&id))
        {
            value["reference"] = json!(name);
        }
        if value["value"].as_str() == Some(&trace.id) {
            value["value"] = json!("<trace-id>");
        }
        value
    };
    let mut result = trace.clone();
    result.final_state = trace
        .final_state
        .iter()
        .map(|(p, v)| (path_name(p), value_name(v)))
        .collect();
    for event in &mut result.events {
        for change in &mut event.changes {
            change.path = path_name(&change.path);
            change.before = change.before.as_ref().map(value_name);
            change.after = change.after.as_ref().map(value_name);
        }
    }
    result
}

pub fn compare(left: &Trace, right: &Trace) -> Value {
    let normalized_left = normalized(left);
    let normalized_right = normalized(right);
    let left = &normalized_left;
    let right = &normalized_right;
    // Match stable call ancestry + source location + occurrence, avoiding frame IDs across runs.
    fn keyed(trace: &Trace) -> BTreeMap<String, &Event> {
        let mut counts = BTreeMap::new();
        let mut result = BTreeMap::new();
        for event in &trace.events {
            let loc = &event.location;
            let base = format!(
                "{}|{}|{}|{}|{}",
                loc.context, loc.file, loc.function, loc.offset, loc.opcode
            );
            let occurrence = counts.entry(base.clone()).or_insert(0usize);
            result.insert(format!("{base}|{occurrence}"), event);
            *occurrence += 1;
        }
        result
    }
    let other = keyed(right);
    let mut first_value = None;
    let mut first_branch = None;
    let left_keys = keyed(left);
    let mut unmatched = other
        .keys()
        .filter(|key| !left_keys.contains_key(*key))
        .count();
    let mut left_events: Vec<_> = keyed(left).into_iter().collect();
    left_events.sort_by_key(|(_, event)| event.id);
    for (key, a) in left_events {
        let Some(b) = other.get(&key) else {
            unmatched += 1;
            continue;
        };
        let values_a: Vec<_> = a.changes.iter().map(|c| (&c.path, &c.after)).collect();
        let values_b: Vec<_> = b.changes.iter().map(|c| (&c.path, &c.after)).collect();
        if first_value.is_none() && values_a != values_b {
            first_value = Some(json!({"left":a.id,"right":b.id}));
        }
        if first_branch.is_none()
            && a.location.branch
            && a.next.as_ref().map(|l| (l.offset, &l.function))
                != b.next.as_ref().map(|l| (l.offset, &l.function))
        {
            first_branch = Some(json!({"left":a.id,"right":b.id}));
        }
    }
    let source_changed = left
        .sources
        .iter()
        .any(|(path, source)| right.sources.get(path).is_some_and(|other| other != source));
    json!({
        "left":left.id, "right":right.id, "first_value":first_value, "first_branch":first_branch,
        "final_diff":diff(&left.final_state, &right.final_state),
        "result_diff": {"before":left.result,"after":right.result},
        "unmatched_events":unmatched,
        "limited":left.status != "complete" || right.status != "complete" || source_changed || unmatched > 0,
        "source_changed":source_changed
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_and_null_are_distinct() {
        let before = State::new();
        let after = BTreeMap::from([("x".into(), Value::Null)]);
        let changes = diff(&before, &after);
        assert!(changes[0].before.is_none());
        assert_eq!(changes[0].after, Some(Value::Null));
    }
    #[test]
    fn source_presence_does_not_imply_modified_source() {
        let mut left = Recorder::new("source comparison".into()).trace;
        left.sources
            .insert("main.php".into(), "<?php echo 1;".into());
        let mut right = left.clone();
        right
            .sources
            .insert("branch.php".into(), "<?php echo 2;".into());
        assert_eq!(compare(&left, &right)["source_changed"], false);
        right
            .sources
            .insert("main.php".into(), "<?php echo 3;".into());
        assert_eq!(compare(&left, &right)["source_changed"], true);
    }

    #[test]
    fn rejects_path_traversal() {
        assert!(!valid_id("../secret"));
        assert!(!valid_id(""));
        assert!(valid_id("abc-123"));
    }
}
