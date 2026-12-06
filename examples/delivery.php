<?php
declare(strict_types=1);

$input = json_decode(getenv('TRACELENS_INPUT') ?: '{"subtotal":510000}', true, flags: JSON_THROW_ON_ERROR);
function calculateDelivery(int $subtotal): array
{
    $shipping = 30000;
    // Deliberate boundary bug: the product rule says free delivery FROM 5000 RUB.
    if ($subtotal > 500000) {
        $shipping = 0;
    }
    return ['subtotal' => $subtotal, 'shipping' => $shipping, 'total' => $subtotal + $shipping];
}

tracelens_start('Delivery threshold');
try {
    $result = calculateDelivery($input['subtotal']);
} finally {
    $traceId = tracelens_finish();
}
if ($path = getenv('TRACELENS_RESULT_FILE')) {
    file_put_contents($path, json_encode(['trace_id' => $traceId, 'result' => $result], JSON_THROW_ON_ERROR));
}
echo json_encode(['trace_id' => $traceId, 'result' => $result]), PHP_EOL;
