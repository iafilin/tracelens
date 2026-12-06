#ifdef HAVE_CONFIG_H
#include "config.h"
#endif
#include "php.h"
#include "SAPI.h"
#include "ext/json/php_json.h"
#include "ext/standard/base64.h"
#include "Zend/zend_smart_str.h"
#include "Zend/zend_observer.h"
#include "Zend/zend_weakrefs.h"
#include "Zend/zend_vm_opcodes.h"
#include <stdbool.h>
#include <ctype.h>

#ifdef ZTS
#error TraceLens currently requires PHP NTS
#endif

extern const char *tl_start(const char *);
extern bool tl_should_capture(void);
extern void tl_snapshot(const char *, size_t);
extern void tl_warning(const char *);
extern void tl_clear_pending(void);
extern const char *tl_end(bool);

static bool active = false;
static bool busy = false;
static zend_execute_data *root_frame = NULL;
static zend_string *last_trace_id = NULL;
static HashTable frames, objects, visited, references, reference_stack, seen_references;
static zend_long frame_sequence, object_sequence, reference_sequence;
static user_opcode_handler_t previous_handlers[256];
static unsigned nodes;
static bool limited;
static zval *current_state, *current_scopes;

static zend_long frame_id(zend_execute_data *frame) {
    zend_ulong key = (zend_ulong)(uintptr_t)frame;
    zval *found = zend_hash_index_find(&frames, key);
    if (found) return Z_LVAL_P(found);
    zval value;
    ZVAL_LONG(&value, ++frame_sequence);
    zend_hash_index_add(&frames, key, &value);
    return frame_sequence;
}

static bool secret(const char *name) {
    const char *words[] = {"password", "passwd", "secret", "token", "authorization", "cookie", "api_key", NULL};
    char lower[256];
    size_t length = strlen(name);
    if (length >= sizeof(lower)) length = sizeof(lower)-1;
    for (size_t i = 0; i < length; i++) lower[i] = tolower((unsigned char)name[i]);
    lower[length] = 0;
    for (int i = 0; words[i]; i++) if (strstr(lower, words[i])) return true;
    const char *extra = getenv("TRACELENS_REDACT");
    if (extra && *extra) {
        char *copy = estrdup(extra);
        char *part = strtok(copy, ",");
        while (part) {
            if (*part && strstr(lower, part)) { efree(copy); return true; }
            part = strtok(NULL, ",");
        }
        efree(copy);
    }
    return false;
}

static zend_string *child_path(const char *parent, zend_string *key, zend_ulong index) {
    if (!key) return strpprintf(0, "%s/" ZEND_ULONG_FMT, parent, index);
    smart_str path = {0};
    smart_str_appends(&path, parent);
    smart_str_appendc(&path, '/');
    php_json_error_code previous_error = JSON_G(error_code);
    zend_string *encoded = php_json_encode_string(ZSTR_VAL(key), ZSTR_LEN(key), 0);
    JSON_G(error_code) = previous_error;
    if (!encoded) {
        const char *hex = "0123456789abcdef";
        smart_str_appends(&path, "~b");
        for (size_t i = 0; i < ZSTR_LEN(key); i++) {
            unsigned char byte = (unsigned char)ZSTR_VAL(key)[i];
            smart_str_appendc(&path, hex[byte >> 4]);
            smart_str_appendc(&path, hex[byte & 15]);
        }
        smart_str_0(&path);
        return path.s;
    }
    zend_string_release(encoded);
    for (size_t i = 0; i < ZSTR_LEN(key); i++) {
        char c = ZSTR_VAL(key)[i];
        if (c == '~') smart_str_appends(&path, "~0");
        else if (c == '/') smart_str_appends(&path, "~1");
        else if (c == 0) smart_str_appends(&path, "~2");
        else smart_str_appendc(&path, c);
    }
    smart_str_0(&path);
    return path.s;
}

static void put_type(const char *path, const char *type) {
    zval node;
    array_init(&node);
    add_assoc_string(&node, "type", (char *)type);
    add_assoc_zval(current_state, path, &node);
}

static zend_long reference_id(zend_reference *reference) {
    zend_ulong key = (zend_ulong)(uintptr_t)reference;
    zend_hash_index_add_empty_element(&seen_references, key);
    zval *found = zend_hash_index_find(&references, key);
    if (found) return Z_LVAL_P(found);
    zval value;
    ZVAL_LONG(&value, ++reference_sequence);
    zend_hash_index_add(&references, key, &value);
    return reference_sequence;
}

static void capture_inner(const char *path, zval *value, unsigned depth);

static void capture_value(const char *path, zval *value, unsigned depth) {
    if (Z_TYPE_P(value) == IS_INDIRECT) value = Z_INDIRECT_P(value);
    if (Z_TYPE_P(value) != IS_REFERENCE) {
        capture_inner(path, value, depth);
        return;
    }
    zend_ulong key = (zend_ulong)(uintptr_t)Z_REF_P(value);
    zend_long id = reference_id(Z_REF_P(value));
    if (zend_hash_index_exists(&reference_stack, key)) {
        zval node;
        array_init(&node);
        add_assoc_string(&node, "type", "reference");
        add_assoc_long(&node, "reference", id);
        add_assoc_zval(current_state, path, &node);
        return;
    }
    zend_hash_index_add_empty_element(&reference_stack, key);
    capture_inner(path, value, depth);
    zend_hash_index_del(&reference_stack, key);
}

static void capture_inner(const char *path, zval *value, unsigned depth) {
    if (++nodes > 10000) { limited = true; return; }
    if (strstr(path, "/_SERVER") || strstr(path, "/_ENV")) { put_type(path, "redacted"); return; }
    if (secret(path)) { put_type(path, "redacted"); return; }
    if (depth > 12) { put_type(path, "truncated"); limited = true; return; }
    if (Z_TYPE_P(value) == IS_INDIRECT) value = Z_INDIRECT_P(value);
    zend_reference *reference = NULL;
    if (Z_TYPE_P(value) == IS_REFERENCE) {
        reference = Z_REF_P(value);
        value = Z_REFVAL_P(value);
    }
    zval node;
    array_init(&node);
    if (reference) add_assoc_long(&node, "reference", reference_id(reference));
    switch (Z_TYPE_P(value)) {
        case IS_UNDEF: add_assoc_string(&node, "type", "uninitialized"); break;
        case IS_NULL: add_assoc_string(&node, "type", "null"); break;
        case IS_TRUE: case IS_FALSE:
            add_assoc_string(&node, "type", "bool");
            add_assoc_bool(&node, "value", Z_TYPE_P(value) == IS_TRUE);
            break;
        case IS_LONG:
            add_assoc_string(&node, "type", "int");
            add_assoc_long(&node, "value", Z_LVAL_P(value));
            break;
        case IS_DOUBLE:
            add_assoc_string(&node, "type", "float");
            if (isfinite(Z_DVAL_P(value))) add_assoc_double(&node, "value", Z_DVAL_P(value));
            else add_assoc_string(&node, "value", isnan(Z_DVAL_P(value)) ? "NaN" : (Z_DVAL_P(value) > 0 ? "Infinity" : "-Infinity"));
            break;
        case IS_STRING: {
            add_assoc_string(&node, "type", "string");
            size_t length = Z_STRLEN_P(value);
            if (length > 4096) { length = 4096; limited = true; add_assoc_bool(&node, "truncated", true); }
            php_json_error_code previous_error = JSON_G(error_code);
            zend_string *encoded = php_json_encode_string(Z_STRVAL_P(value), length, 0);
            JSON_G(error_code) = previous_error;
            if (encoded) {
                zend_string_release(encoded);
                add_assoc_stringl(&node, "value", Z_STRVAL_P(value), length);
            } else {
                add_assoc_string(&node, "type", "binary");
                add_assoc_str(&node, "base64", php_base64_encode((const unsigned char *)Z_STRVAL_P(value), length));
            }
            break;
        }
        case IS_ARRAY: {
            add_assoc_string(&node, "type", "array");
            add_assoc_long(&node, "length", zend_hash_num_elements(Z_ARR_P(value)));
            add_assoc_zval(current_state, path, &node);
            zend_string *key;
            zend_ulong index;
            zval *item;
            ZEND_HASH_FOREACH_KEY_VAL(Z_ARR_P(value), index, key, item) {
                if (nodes >= 10000) { limited = true; break; }
                zend_string *child = child_path(path, key, index);
                capture_value(ZSTR_VAL(child), item, depth + 1);
                zend_string_release(child);
            } ZEND_HASH_FOREACH_END();
            return;
        }
        case IS_OBJECT: {
            zend_object *object = Z_OBJ_P(value);
            zend_ulong weak_key = zend_object_to_weakref_key(object);
            zval *identity = zend_hash_index_find(&objects, weak_key);
            if (!identity) {
                zval id;
                ZVAL_LONG(&id, ++object_sequence);
                identity = zend_weakrefs_hash_add(&objects, object, &id);
            }
            zend_long id = Z_LVAL_P(identity);
            add_assoc_string(&node, "type", "object");
            add_assoc_long(&node, "id", id);
            add_assoc_str(&node, "class", zend_string_copy(object->ce->name));
            add_assoc_zval(current_state, path, &node);
            if (zend_hash_index_exists(&visited, id)) return;
            zend_hash_index_add_empty_element(&visited, id);
            zend_string *base = strpprintf(0, "objects/" ZEND_LONG_FMT "/props", id);
            zend_string *scope = strpprintf(0, "%s/", ZSTR_VAL(base));
            add_next_index_str(current_scopes, scope);
            // Access raw slots; never invoke get_properties, hooks or lazy initialization.
            for (int i = 0; i < object->ce->default_properties_count; i++) {
                zend_property_info *info = object->ce->properties_info_table[i];
                if (!info) continue;
                zend_string *child = child_path(ZSTR_VAL(base), info->name, 0);
                capture_value(ZSTR_VAL(child), OBJ_PROP_NUM(object, i), depth + 1);
                zend_string_release(child);
            }
            if (object->properties) {
                zend_string *key;
                zend_ulong index;
                zval *item;
                ZEND_HASH_FOREACH_KEY_VAL(object->properties, index, key, item) {
                    if (nodes >= 10000) { limited = true; break; }
                    zend_string *child = child_path(ZSTR_VAL(base), key, index);
                    capture_value(ZSTR_VAL(child), item, depth + 1);
                    zend_string_release(child);
                } ZEND_HASH_FOREACH_END();
            }
            if (object->ce->type == ZEND_INTERNAL_CLASS && object->handlers != zend_get_std_object_handlers() && !zend_string_equals_literal(object->ce->name, "Closure")) limited = true;
            zend_string_release(base);
            return;
        }
        case IS_RESOURCE:
            add_assoc_string(&node, "type", "resource");
            add_assoc_long(&node, "id", Z_RES_HANDLE_P(value));
            break;
        default: add_assoc_string(&node, "type", "opaque"); limited = true;
    }
    add_assoc_zval(current_state, path, &node);
}

static bool branch_opcode(zend_uchar opcode) {
    switch (opcode) {
        case ZEND_JMP: case ZEND_JMPZ: case ZEND_JMPNZ: case ZEND_JMPZ_EX: case ZEND_JMPNZ_EX:
        case ZEND_JMP_SET: case ZEND_COALESCE: case ZEND_JMP_NULL:
        case ZEND_FE_RESET_R: case ZEND_FE_RESET_RW: case ZEND_FE_FETCH_R: case ZEND_FE_FETCH_RW:
        case ZEND_SWITCH_LONG: case ZEND_SWITCH_STRING: case ZEND_MATCH:
            return true;
        default: return false;
    }
}

static bool valid_opline(zend_execute_data *frame) {
    uintptr_t current = (uintptr_t)frame->opline;
    uintptr_t first = (uintptr_t)frame->func->op_array.opcodes;
    uintptr_t last = first + sizeof(zend_op) * frame->func->op_array.last;
    return current >= first && current < last;
}

static void location(zval *out, zend_execute_data *frame) {
    array_init(out);
    add_assoc_long(out, "frame", frame_id(frame));
    zend_op_array *ops = &frame->func->op_array;
    const zend_op *op = frame->opline;
    add_assoc_str(out, "file", zend_string_copy(ops->filename));
    add_assoc_long(out, "line", valid_opline(frame) ? op->lineno : ops->line_start);
    add_assoc_string(out, "function", ops->function_name ? ZSTR_VAL(ops->function_name) : "{main}");
    const char *opcode = op ? zend_get_opcode_name(op->opcode) : "ZEND_ENTRY";
    add_assoc_string(out, "opcode", (char *)(opcode ? opcode + 5 : "UNKNOWN"));
    add_assoc_long(out, "offset", valid_opline(frame) ? op - ops->opcodes : 0);
    add_assoc_bool(out, "branch", op && (branch_opcode(op->opcode) || zend_is_smart_branch(op)));
    smart_str context = {0};
    for (zend_execute_data *parent = frame->prev_execute_data; parent; parent = parent->prev_execute_data) {
        if (!parent->func || !ZEND_USER_CODE(parent->func->type)) continue;
        smart_str_append(&context, parent->func->op_array.filename);
        smart_str_appendc(&context, ':');
        smart_str_append_long(&context, valid_opline(parent) ? parent->opline - parent->func->op_array.opcodes : 0);
        smart_str_appendc(&context, '/');
    }
    smart_str_0(&context);
    if (context.s) add_assoc_str(out, "context", context.s);
    else add_assoc_string(out, "context", "");
}

static void snapshot(zend_execute_data *frame) {
    if (!active || busy || !tl_should_capture() || !frame || !frame->func || !ZEND_USER_CODE(frame->func->type)) return;
    busy = true;
    nodes = 0; limited = false;
    zend_hash_clean(&visited);
    zend_hash_clean(&seen_references);
    zval root, state, scopes, stack, loc;
    array_init(&root); array_init(&state); array_init(&scopes); array_init(&stack);
    current_state = &state; current_scopes = &scopes;
    location(&loc, frame);
    add_assoc_zval(&root, "location", &loc);
    for (zend_execute_data *cursor = frame; cursor; cursor = cursor->prev_execute_data) {
        if (!cursor->func || !ZEND_USER_CODE(cursor->func->type)) continue;
        zval frame_loc;
        location(&frame_loc, cursor);
        add_next_index_zval(&stack, &frame_loc);
        zend_long id = frame_id(cursor);
        zend_string *scope = strpprintf(0, "frames/" ZEND_LONG_FMT "/vars/", id);
        add_next_index_str(&scopes, zend_string_copy(scope));
        zend_op_array *ops = &cursor->func->op_array;
        for (int i = 0; i < ops->last_var; i++) {
            zend_string *base = strpprintf(0, "frames/" ZEND_LONG_FMT "/vars", id);
            zend_string *path = child_path(ZSTR_VAL(base), ops->vars[i], 0);
            capture_value(ZSTR_VAL(path), ZEND_CALL_VAR_NUM(cursor, i), 0);
            zend_string_release(base);
            zend_string_release(path);
        }
        if (Z_TYPE(cursor->This) == IS_OBJECT) {
            zend_string *path = strpprintf(0, "%s$this", ZSTR_VAL(scope));
            capture_value(ZSTR_VAL(path), &cursor->This, 0);
            zend_string_release(path);
        }
        if (ZEND_CALL_INFO(cursor) & ZEND_CALL_HAS_SYMBOL_TABLE) {
            zend_string *key; zval *item;
            ZEND_HASH_FOREACH_STR_KEY_VAL(cursor->symbol_table, key, item) {
                if (!key || zend_string_equals_literal(key, "GLOBALS")) continue;
                zend_string *base = strpprintf(0, "frames/" ZEND_LONG_FMT "/vars", id);
                zend_string *path = child_path(ZSTR_VAL(base), key, 0);
                capture_value(ZSTR_VAL(path), item, 0);
                zend_string_release(base); zend_string_release(path);
            } ZEND_HASH_FOREACH_END();
        }
        zend_string_release(scope);
        if (cursor == root_frame) break;
    }
    convert_to_object(&state);
    add_assoc_zval(&root, "state", &state);
    add_assoc_zval(&root, "scopes", &scopes);
    add_assoc_zval(&root, "stack", &stack);
    add_assoc_bool(&root, "limited", limited);
    php_json_error_code previous_json_error = JSON_G(error_code);
    smart_str json = {0};
    if (php_json_encode(&json, &root, PHP_JSON_INVALID_UTF8_SUBSTITUTE) == SUCCESS && json.s) {
        tl_snapshot(ZSTR_VAL(json.s), ZSTR_LEN(json.s));
    } else tl_warning("Cannot encode snapshot");
    JSON_G(error_code) = previous_json_error;
    smart_str_free(&json);
    zend_ulong reference_key;
    ZEND_HASH_FOREACH_NUM_KEY(&references, reference_key) {
        if (!zend_hash_index_exists(&seen_references, reference_key)) zend_hash_index_del(&references, reference_key);
    } ZEND_HASH_FOREACH_END();
    zval_ptr_dtor(&root);
    busy = false;
}

static int opcode_handler(zend_execute_data *execute_data) {
    if (active) {
        snapshot(execute_data);
        if (execute_data->opline->opcode == ZEND_YIELD || execute_data->opline->opcode == ZEND_YIELD_FROM) {
            tl_warning("Generator suspension is outside supported coverage");
        }
    }
    user_opcode_handler_t previous = previous_handlers[execute_data->opline->opcode];
    return previous ? previous(execute_data) : ZEND_USER_OPCODE_DISPATCH;
}

static void call_begin(zend_execute_data *frame) {
    if (!active || !ZEND_USER_CODE(frame->func->type)) return;
    // The parent call has completed dispatch; seed the callee before its first operation.
    snapshot(frame);
    tl_clear_pending();
}

static void call_end(zend_execute_data *frame, zval *return_value) {
    (void)return_value;
    if (active && ZEND_USER_CODE(frame->func->type)) {
        snapshot(frame);
        tl_clear_pending();
        if (frame->prev_execute_data) snapshot(frame->prev_execute_data);
    }
    zend_hash_index_del(&frames, (zend_ulong)(uintptr_t)frame);
}

static zend_observer_fcall_handlers observe(zend_execute_data *frame) {
    (void)frame;
    return (zend_observer_fcall_handlers){call_begin, call_end};
}

static void fiber_switch(zend_fiber_context *from, zend_fiber_context *to) {
    (void)from; (void)to;
    if (active) tl_warning("Fiber switch is outside supported coverage");
}

ZEND_BEGIN_ARG_WITH_RETURN_TYPE_INFO_EX(arginfo_start, 0, 1, IS_STRING, 1)
    ZEND_ARG_TYPE_INFO(0, label, IS_STRING, 0)
ZEND_END_ARG_INFO()
ZEND_BEGIN_ARG_WITH_RETURN_TYPE_INFO_EX(arginfo_end, 0, 0, IS_STRING, 1)
ZEND_END_ARG_INFO()

PHP_FUNCTION(tracelens_start) {
    zend_string *label;
    ZEND_PARSE_PARAMETERS_START(1,1) Z_PARAM_STR(label) ZEND_PARSE_PARAMETERS_END();
    if (active) RETURN_NULL();
    const char *id = tl_start(ZSTR_VAL(label));
    if (!id) RETURN_NULL();
    active = true;
    if (last_trace_id) { zend_string_release(last_trace_id); last_trace_id = NULL; }
    if (INI_BOOL("opcache.enable") && (strcmp(sapi_module.name, "cli") != 0 || INI_BOOL("opcache.enable_cli"))) tl_warning("OPcache must be disabled for complete opcode coverage");
    root_frame = execute_data->prev_execute_data;
    snapshot(execute_data->prev_execute_data);
    tl_clear_pending();
    RETURN_STRING(id);
}

PHP_FUNCTION(tracelens_finish) {
    ZEND_PARSE_PARAMETERS_NONE();
    if (!active) RETURN_NULL();
    snapshot(execute_data->prev_execute_data);
    active = false;
    const char *id = tl_end(true);
    if (!id) RETURN_NULL();
    last_trace_id = zend_string_init(id, strlen(id), 0);
    RETURN_STRING(id);
}

PHP_FUNCTION(tracelens_last_id) {
    ZEND_PARSE_PARAMETERS_NONE();
    if (!last_trace_id) RETURN_NULL();
    RETURN_STR_COPY(last_trace_id);
}

static const zend_function_entry functions[] = {
    PHP_FE(tracelens_start, arginfo_start)
    PHP_FE(tracelens_finish, arginfo_end)
    PHP_FE(tracelens_last_id, arginfo_end)
    PHP_FALIAS(debugger_start, tracelens_start, arginfo_start)
    PHP_FALIAS(debugger_end, tracelens_finish, arginfo_end)
    PHP_FALIAS(debugger_last_trace_id, tracelens_last_id, arginfo_end)
    PHP_FE_END
};

PHP_MINIT_FUNCTION(tracelens) {
    for (unsigned i = 0; i <= ZEND_VM_LAST_OPCODE; i++) {
        previous_handlers[i] = zend_get_user_opcode_handler(i);
        zend_set_user_opcode_handler(i, opcode_handler);
    }
    zend_observer_fcall_register(observe);
    zend_observer_fiber_switch_register(fiber_switch);
    return SUCCESS;
}
PHP_RINIT_FUNCTION(tracelens) {
    active = busy = false;
    last_trace_id = NULL;
    frame_sequence = object_sequence = reference_sequence = 0;
    zend_hash_init(&frames, 16, NULL, NULL, 0);
    zend_hash_init(&objects, 16, NULL, NULL, 0);
    zend_hash_init(&visited, 16, NULL, NULL, 0);
    zend_hash_init(&references, 16, NULL, NULL, 0);
    zend_hash_init(&reference_stack, 16, NULL, NULL, 0);
    zend_hash_init(&seen_references, 16, NULL, NULL, 0);
    return SUCCESS;
}
PHP_RSHUTDOWN_FUNCTION(tracelens) {
    if (active) { active = false; tl_end(false); }
    zend_ulong key;
    ZEND_HASH_FOREACH_NUM_KEY(&objects, key) {
        zend_weakrefs_hash_del(&objects, zend_weakref_key_to_object(key));
    } ZEND_HASH_FOREACH_END();
    zend_hash_destroy(&objects);
    zend_hash_destroy(&frames);
    zend_hash_destroy(&visited);
    zend_hash_destroy(&references);
    zend_hash_destroy(&reference_stack);
    zend_hash_destroy(&seen_references);
    if (last_trace_id) { zend_string_release(last_trace_id); last_trace_id = NULL; }
    return SUCCESS;
}

zend_module_entry tracelens_module_entry = {
    STANDARD_MODULE_HEADER, "tracelens", functions,
    PHP_MINIT(tracelens), NULL, PHP_RINIT(tracelens), PHP_RSHUTDOWN(tracelens),
    NULL, "0.1.0", STANDARD_MODULE_PROPERTIES
};
#ifdef COMPILE_DL_TRACELENS
ZEND_GET_MODULE(tracelens)
#endif
