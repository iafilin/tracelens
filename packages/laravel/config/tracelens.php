<?php

use TraceLens\Laravel\Scenario;

return [
    'scenarios' => [
        'delivery' => new Scenario(
            inputs: [
                'subtotal' => ['type' => 'integer', 'default' => 510000, 'min' => 0, 'max' => 1000000000],
            ],
            fixture: static function (array $input): void {
                // Add migrations, seeded records and explicit Http::fake mappings for your scenario.
            },
            execute: static function (array $input): array {
                $subtotal = $input['subtotal'];
                $shipping = 30000;
                if ($subtotal > 500000) {
                    $shipping = 0;
                }
                return ['subtotal' => $subtotal, 'shipping' => $shipping, 'total' => $subtotal + $shipping];
            },
        ),
    ],
];
