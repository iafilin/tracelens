<?php
declare(strict_types=1);

namespace TraceLens\Laravel;

use Closure;
use Illuminate\Contracts\Http\Kernel;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Artisan;

final readonly class Scenario
{
    /** The fixture must reset application data and register all external HTTP fakes. */
    public function __construct(
        public array $inputs,
        public Closure $fixture,
        public Closure $execute,
        public bool $automaticRecording = true,
    ) {}

    public static function http(array $inputs, Closure $fixture, string $method, string $uri, bool $automaticRecording = true): self
    {
        return new self($inputs, $fixture, static function (array $input) use ($method, $uri): array {
            $request = Request::create($uri, $method, server: [
                'CONTENT_TYPE' => 'application/json',
                'HTTP_ACCEPT' => 'application/json',
            ], content: json_encode($input, JSON_THROW_ON_ERROR));
            $kernel = app(Kernel::class);
            $response = $kernel->handle($request);
            try {
                $body = $response->getContent();
                try {
                    $body = json_decode($body, true, flags: JSON_THROW_ON_ERROR);
                } catch (\JsonException) {
                    // Preserve plain-text responses for review.
                }
                return ['status' => $response->getStatusCode(), 'body' => $body];
            } finally {
                $kernel->terminate($request, $response);
            }
        }, $automaticRecording);
    }

    public static function artisan(array $inputs, Closure $fixture, string $command, Closure $arguments, bool $automaticRecording = true): self
    {
        return new self($inputs, $fixture, static function (array $input) use ($command, $arguments): array {
            $exitCode = Artisan::call($command, $arguments($input));
            return ['exit_code' => $exitCode, 'output' => Artisan::output()];
        }, $automaticRecording);
    }

    public function validate(array $input): array
    {
        if (array_diff_key($input, $this->inputs)) {
            throw new \InvalidArgumentException('Unknown scenario input');
        }
        $validated = [];
        foreach ($this->inputs as $name => $definition) {
            $value = array_key_exists($name, $input) ? $input[$name] : $definition['default'];
            $valid = match ($definition['type']) {
                'integer' => is_int($value)
                    && (!isset($definition['min']) || $value >= $definition['min'])
                    && (!isset($definition['max']) || $value <= $definition['max']),
                'string' => is_string($value),
                'boolean' => is_bool($value),
                default => false,
            };
            if (!$valid) {
                throw new \InvalidArgumentException("Invalid input {$name}");
            }
            $validated[$name] = $value;
        }
        return $validated;
    }
}
