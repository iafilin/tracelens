'use strict';
const $ = id => document.getElementById(id);
const params = new URLSearchParams(location.hash.slice(1));
let token = params.get('token') || sessionStorage.getItem('tracelens-token') || '';
if (token) sessionStorage.setItem('tracelens-token', token);
let current, selected = null, activeAction = null, comparisonPair = null;
const el = (tag, text, className) => {
  const node = document.createElement(tag);
  if (text !== undefined) node.textContent = text;
  if (className) node.className = className;
  return node;
};
async function api(path, body) {
  const response = await fetch('/api/' + path, {
    method: body === undefined ? 'GET' : 'POST',
    headers: {Authorization:'Bearer ' + token, 'Content-Type':'application/json'},
    body: body === undefined ? undefined : JSON.stringify(body)
  });
  if (!response.ok) throw new Error(await response.text());
  return response.json();
}
function message(text) { $('message').textContent = text; $('message').hidden = !text; }
function format(value) {
  if (value === undefined || value === null) return 'отсутствует';
  if (!value.type) return JSON.stringify(value);
  if (value.type === 'object') return value.class + ' #' + value.id;
  if (value.type === 'binary') return 'base64 ' + value.base64;
  if (value.type === 'array') return 'array(' + value.length + ')';
  if ('value' in value) return JSON.stringify(value.value);
  return value.type;
}
function pathLabel(path) {
  const variable = path.indexOf('/vars/');
  if (variable >= 0) return '$' + path.slice(variable + 6).split('/').map(p => p.replaceAll('~1','/').replaceAll('~0','~').replaceAll('~2','\\0')).join('.');
  return path.replace(/^objects\/([^/]+)\/props\//, '#$1.').replaceAll('/','.');
}
function pathElement(path) {
  const node = el('div',pathLabel(path),'path');
  node.title = path;
  return node;
}
function changeView(change) {
  const block = el('div', undefined, 'change');
  block.append(pathElement(change.path), el('div', '− ' + format(change.before), 'before'), el('div', '+ ' + format(change.after), 'after'));
  return block;
}
async function load(id, event = null) {
  if (comparisonPair && !comparisonPair.includes(id)) $('comparison').hidden = true;
  current = await api('traces/' + encodeURIComponent(id));
  selected = event;
  activeAction = null;
  const trace = current.trace;
  $('title').textContent = trace.label;
  $('subtitle').textContent = trace.id + (trace.scenario ? ' · ' + trace.scenario : '');
  $('status').textContent = trace.status === 'complete' ? 'Запись завершена' : 'Неполная запись';
  message(trace.warnings.join(' · '));
  $('input').value = JSON.stringify(trace.input || {}, null, 2);
  $('experiments').hidden = !trace.scenario;
  $('actions').replaceChildren();
  for (const action of current.actions) {
    const button = el('button', action.title);
    button.onclick = () => {
      activeAction = action.id;
      $('input').value = JSON.stringify(action.input, null, 2);
      $('input').focus();
    };
    $('actions').append(button);
  }
  $('traces').value = id;
  selectEvent(event);
}
function selectEvent(id) {
  if (id !== null && !current.trace.events[id]) id = null;
  selected = id;
  const hash = new URLSearchParams({trace:current.trace.id});
  if (id !== null) hash.set('event', id);
  history.replaceState(null, '', '#' + hash);
  renderTimeline();
  renderDetail();
  renderState();
}
function renderTimeline() {
  const query = $('filter').value.toLowerCase();
  $('timeline').replaceChildren();
  $('count').textContent = current.trace.events.length + ' событий';
  for (const event of current.trace.events) {
    if (query && !JSON.stringify(event).toLowerCase().includes(query)) continue;
    const loc = event.location;
    const button = el('button', undefined, 'event' + (event.id === selected ? ' selected' : ''));
    button.append(el('span', '#' + event.id + ' · ' + event.kind, 'tag'), el('strong', loc.function), el('small', loc.file.split('/').pop() + ':' + loc.line + ' · ' + loc.opcode));
    button.onclick = () => selectEvent(event.id);
    $('timeline').append(button);
  }
}
function renderDetail() {
  for (const id of ['diff','notes','stack','source','result']) $(id).replaceChildren();
  const event = selected === null ? null : current.trace.events[selected];
  $('detail-title').textContent = event ? 'Изменения · #' + event.id : 'Итоговое состояние';
  $('location').textContent = event ? event.location.function + ':' + event.location.line : '';
  if (!event) {
    $('result').append(el('pre', JSON.stringify(current.trace.result, null, 2)));
    for (const note of current.notes) renderNote(note);
    return;
  }
  for (const change of event.changes) $('diff').append(changeView(change));
  if (!event.changes.length) $('diff').append(el('p', 'Значения не изменились', 'empty'));
  if (event.location.branch && event.next) {
    $('diff').append(el('p', 'Выбран переход к ' + event.next.file.split('/').pop() + ':' + event.next.line + ' · операция ' + event.next.offset, 'pill'));
  }
  for (const note of current.notes.filter(n => n.event === event.id)) renderNote(note);
  $('stack').append(el('h2','Стек вызовов'));
  for (const frame of event.stack) $('stack').append(el('span', frame.function + ' · ' + frame.file + ':' + frame.line, 'stack-row'));
  const source = current.trace.sources[event.location.file];
  $('source').append(el('h2',event.location.file));
  if (current.changed_sources.includes(event.location.file)) $('source').append(el('p','Рабочий файл изменился. Показан исходник записанного прогона.', 'pill'));
  if (source !== undefined) {
    const pre = el('pre');
    source.split('\n').forEach((text, index) => {
      const line = el('span',undefined,'code-line' + (index + 1 === event.location.line ? ' active' : ''));
      line.append(el('span',String(index + 1),'line-number'),document.createTextNode(text));
      pre.append(line);
    });
    $('source').append(pre);
    pre.querySelector('.active')?.scrollIntoView({block:'nearest'});
  } else $('source').append(el('p','Исходник не сохранён', 'empty'));
}
function renderNote(note) {
  const block = el('div',undefined,'note');
  const link = el('button','#' + note.event);
  link.onclick = () => selectEvent(note.event);
  block.append(el('small',note.kind === 'observation' ? 'Наблюдение агента · ' : 'Интерпретация агента · '),link,el('p',note.text));
  $('notes').append(block);
}
function renderState() {
  const trace = current.trace;
  const state = {...(selected === null ? trace.final_state : trace.initial)};
  if (selected !== null) for (const event of trace.events) {
    if (event.id > selected) break;
    for (const change of event.changes) {
      if (change.after === null) delete state[change.path];
      else state[change.path] = change.after;
    }
  }
  $('state-label').textContent = selected === null ? 'Финал' : 'После #' + selected;
  $('state').replaceChildren();
  const query = $('state-filter').value.toLowerCase();
  for (const [path,value] of Object.entries(state)) {
    if (query && !path.toLowerCase().includes(query)) continue;
    if (!query && /\/vars\/(_[A-Z]+|argc|argv)(\/|$)/.test(path)) continue;
    if (value.type === 'uninitialized' && !query) continue;
    const field = el('div',undefined,'field');
    field.append(pathElement(path),el('div',format(value),'value'));
    const history = trace.history[path];
    const links = el('div',undefined,'links');
    const changesSoFar = history?.events.filter(id => selected === null || id <= selected) || [];
    const created = history?.created !== null && (selected === null || history?.created <= selected) ? history?.created : null;
    const last = changesSoFar.length ? changesSoFar[changesSoFar.length - 1] : null;
    for (const [label,event] of [['Где появилось',created],['Где изменилось',last]]) {
      const button = el('button',label);
      button.disabled = event === null || event === undefined;
      button.onclick = () => selectEvent(event);
      links.append(button);
    }
    if (history?.existed_at_start) links.append(el('small','Было на старте'));
    const scopes = selected === null ? trace.active_scopes : trace.events[selected].active_scopes;
    if (scopes && !scopes.some(scope => path.startsWith(scope))) field.append(el('small','Последнее состояние завершённого вызова'));
    field.append(links);
    $('state').append(field);
  }
}
async function renderComparison(comparison, result) {
  comparisonPair = [comparison.left, comparison.right];
  const panel = $('comparison');
  panel.hidden = false;
  panel.replaceChildren(el('h2','Сравнение с исходным прогоном'));
  if (result.expectation_met !== null && result.expectation_met !== undefined) panel.append(el('p',result.expectation_met ? 'Ожидание совпало с результатом' : 'Результат отличается от ожидания'));
  if (comparison.limited) panel.append(el('p','Сопоставление частичное. Некоторые события или исходники различаются.', 'pill'));
  const links = el('div',undefined,'comparison-links');
  for (const [label,pair] of [['Первое изменение данных',comparison.first_value],['Первое расхождение веток',comparison.first_branch]]) {
    if (!pair) continue;
    const button = el('button',label);
    button.onclick = () => load(comparison.right,pair.right).catch(e=>message(e.message));
    links.append(button);
  }
  const base = el('button','Открыть исходный прогон');
  base.onclick = () => load(comparison.left).catch(e=>message(e.message));
  links.append(base);
  panel.append(links);
  const resultChanges = el('div', undefined, 'result-changes');
  const before = comparison.result_diff.before || {};
  const after = comparison.result_diff.after || {};
  for (const key of new Set([...Object.keys(before), ...Object.keys(after)])) {
    if (JSON.stringify(before[key]) === JSON.stringify(after[key])) continue;
    const block = el('div', undefined, 'result-change');
    block.append(el('small',key), el('div',JSON.stringify(before[key]) + ' → ' + JSON.stringify(after[key])));
    resultChanges.append(block);
  }
  panel.append(resultChanges);
  if (comparison.final_diff.length) {
    const details = el('details');
    details.append(el('summary','Все изменения данных · ' + comparison.final_diff.length));
    for (const change of comparison.final_diff) details.append(changeView(change));
    panel.append(details);
  }
}
$('run-form').onsubmit = async event => {
  event.preventDefault();
  $('run-button').disabled = true;
  message('Выполняется новый сценарий…');
  try {
    const result = await api('traces/' + current.trace.id + '/run', {action:activeAction,input:JSON.parse($('input').value)});
    await refreshList();
    await load(result.id);
    if (result.comparison) await renderComparison(result.comparison,result);
  } catch (error) { message(error.message); }
  finally { $('run-button').disabled = false; }
};
$('final').onclick = () => current && selectEvent(null);
$('filter').oninput = () => current && renderTimeline();
$('state-filter').oninput = () => current && renderState();
$('traces').onchange = () => load($('traces').value).catch(e=>message(e.message));
async function refreshList() {
  const traces = await api('traces');
  $('traces').replaceChildren(...traces.map(t => {
    const option = el('option', t.label + ' · ' + t.id.slice(0,12));
    option.value = t.id;
    return option;
  }));
  return traces;
}
(async () => {
  try {
    const traces = await refreshList();
    const id = params.get('trace') || traces[0]?.id;
    if (id) await load(id,params.has('event') ? Number(params.get('event')) : null);
    else message('Запишите сценарий через tracelens_start() и tracelens_finish().');
  } catch(error) { message(error.message); }
})();
