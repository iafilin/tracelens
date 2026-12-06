<?php
if (extension_loaded('xdebug')) {
    xdebug_start_trace(getenv('TRACELENS_XDEBUG_OUTPUT'));
} else {
    tracelens_start('baseline');
}
function baselineMutation(&$value) { $value = 7; }
$x = 1; $x = 2;
baselineMutation($x);
if ($x === 7) { $result = 'yes'; } else { $result = 'no'; }
$x = 99;
if (extension_loaded('xdebug')) {
    xdebug_stop_trace();
} else {
    echo tracelens_finish(), PHP_EOL;
}
