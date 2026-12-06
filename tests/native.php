<?php
declare(strict_types=1);

$root = dirname(__DIR__);
$directory = sys_get_temp_dir().'/tracelens-test-'.bin2hex(random_bytes(6));
mkdir($directory, 0700, true);
putenv('TRACELENS_DIR='.$directory);
function check(bool $value, string $message): void {
    if (!$value) throw new RuntimeException($message);
}
function recorded(string $directory, string $id): array {
    return json_decode(file_get_contents("$directory/$id.json"), true, flags: JSON_THROW_ON_ERROR);
}
function changedTo(array $trace, string $suffix, mixed $value): array {
    return array_values(array_filter($trace['events'], static function ($event) use ($suffix, $value) {
        foreach ($event['changes'] as $change) {
            if (str_ends_with($change['path'], $suffix) && ($change['after']['value'] ?? null) === $value && ($change['before']['value'] ?? null) !== $value) return true;
        }
        return false;
    }));
}
function throughReference(&$target): void { $target = 7; }
#[AllowDynamicProperties]
class TracedObject {
    public int $uninitialized;
    public string $status = 'new';
    public function __debugInfo(): array { throw new RuntimeException('Debug hook invoked'); }
}
$id = tracelens_start('native acceptance');
check(tracelens_start('nested') === null, 'Nested start must return null');
$x = 1; $x = 2;
throughReference($x);
if ($x === 7) { $branch = 'yes'; } else { $branch = 'no'; }
$object = new TracedObject();
$alias = $object;
$alias->status = 'paid';
$object->self = $object;
$array = ['price' => 100];
$copy = $array;
$copy['price'] = 200;
unset($array['price']);
$password = getenv('TRACELENS_TEST_SECRET') ?: 'fixture-sensitive-value';
$x = 99;
$finished = tracelens_finish();
check($id === $finished, 'Trace IDs differ');
check(tracelens_last_id() === $id, 'Last trace ID differs');
check(function_exists('debugger_start') && function_exists('debugger_end'), 'Compatibility aliases missing');
$legacy = debugger_start('legacy aliases');
$legacyValue = 5;
check(debugger_end() === $legacy, 'Compatibility aliases failed');
check(debugger_last_trace_id() === $legacy, 'Legacy last ID alias failed');
check(tracelens_finish() === null, 'End without start must return null');
$trace = recorded($directory, $id);
$one = changedTo($trace, '/x', 1);
$two = changedTo($trace, '/x', 2);
check(count($one) === 1 && count($two) === 1 && $one[0]['location']['line'] === $two[0]['location']['line'], 'Two writes on one line must be distinct');
$seven = changedTo($trace, '/x', 7);
check(count($seven) === 1 && $seven[0]['location']['function'] === 'throughReference', 'Reference write must point into callee');
check(count(changedTo($trace, '/x', 99)) === 1, 'Last mutation was lost');
check(count(array_filter($trace['events'], fn($e) => $e['location']['branch'])) > 0, 'Branch transition missing');
check(count(changedTo($trace, '/status', 'paid')) === 1, 'Object write missing');
check(count(changedTo($trace, '/copy/price', 200)) === 1, 'Copy-on-write missing');
check(count(changedTo($trace, '/array/price', 200)) === 0, 'Copy-on-write altered original');
$state = $trace['final_state'];
check(count(array_filter($state, fn($v) => ($v['type'] ?? '') === 'redacted')) > 0, 'Secret was not redacted');
check(!str_contains(json_encode($trace['events']), getenv('TRACELENS_TEST_SECRET') ?: 'fixture-sensitive-value'), 'Secret leaked in events');
check(count(array_filter($state, fn($v) => ($v['type'] ?? '') === 'uninitialized')) > 0, 'Typed uninitialized property missing');
$second = tracelens_start('second trace');
$next = 42;
tracelens_finish();
check($second !== $id, 'IDs must be unique');
check(recorded($directory, $second)['label'] === 'second trace', 'Second trace contaminated');
putenv('TRACELENS_MAX_EVENTS=2');
$limitedId = tracelens_start('limited');
$a = 1; $a = 2; $a = 3; $a = 4;
tracelens_finish();
check(recorded($directory, $limitedId)['status'] === 'incomplete', 'Event limit must mark incomplete');
putenv('TRACELENS_MAX_EVENTS');
echo "Native acceptance passed\n";
