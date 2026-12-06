<?php
$record = getenv('RECORD') === '1';
if ($record) tracelens_start('benchmark');
$total = 0;
for ($i = 0; $i < 1000; $i++) {
    $total += $i;
}
if ($record) tracelens_finish();
echo $total;
