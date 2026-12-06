<?php
function mutate(&$value) { $value = 7; }
tracelens_start('operations');
$x = 1; $x = 2;
mutate($x);
$unchanged = false;
if ($x === 7) { $unchanged = true; }
$object = new stdClass();
$object->status = 'draft';
$alias = $object;
$alias->status = 'paid';
$array = ['price' => 100];
$copy = $array;
$copy['price'] = 200;
$password = 'do-not-record-me';
unset($array['price']);
$x = 99;
$id = tracelens_finish();
echo $id, PHP_EOL;
