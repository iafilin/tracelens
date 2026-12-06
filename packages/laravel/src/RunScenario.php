<?php
declare(strict_types=1);

namespace TraceLens\Laravel;

use Illuminate\Console\Command;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Mail;
use Illuminate\Support\Facades\Notification;

final class RunScenario extends Command
{
    protected $signature = 'tracelens:run {scenario}';
    protected $description = 'Execute a registered TraceLens scenario in an isolated test process';

    private static function record(Scenario $scenario, array $input, string $name): array
    {
        if ($scenario->automaticRecording) { tracelens_start($name); }
        $previousTrace = tracelens_last_id();
        try {
            $result = ($scenario->execute)($input);
        } finally {
            $traceId = $scenario->automaticRecording ? tracelens_finish() : tracelens_last_id();
        }
        if (!$scenario->automaticRecording && $traceId === $previousTrace) {
            throw new \RuntimeException('Scenario did not finish a marked recording region');
        }
        return [$traceId, $result];
    }

    public function handle(): int
    {
        if (!extension_loaded('tracelens')) {
            throw new \RuntimeException('Load the TraceLens extension first');
        }
        if (!app()->environment('testing') || app()->configurationIsCached()) {
            throw new \RuntimeException('TraceLens scenarios require APP_ENV=testing and uncached configuration');
        }
        $runDirectory = realpath(getenv('TRACELENS_RUN_DIR') ?: '');
        $database = realpath(getenv('DB_DATABASE') ?: '');
        $resultFile = getenv('TRACELENS_RESULT_FILE');
        if (!$runDirectory || !$database || dirname($database) !== $runDirectory || dirname($resultFile ?: '') !== $runDirectory) {
            throw new \RuntimeException('Launch scenarios through tracelens run');
        }
        $name = $this->argument('scenario');
        $scenario = config("tracelens.scenarios.{$name}");
        if (!$scenario instanceof Scenario) {
            throw new \InvalidArgumentException("Unknown scenario {$name}");
        }
        $input = $scenario->validate(json_decode(getenv('TRACELENS_INPUT') ?: '{}', true, flags: JSON_THROW_ON_ERROR));
        // Replace configured connections before fixture migrations or application queries.
        foreach (array_keys(config('database.connections', [])) as $connection) {
            DB::purge($connection);
        }
        config([
            'database.default' => 'sqlite',
            'database.connections' => ['sqlite' => [
                'driver' => 'sqlite', 'database' => $database, 'prefix' => '', 'foreign_key_constraints' => true,
            ]],
            'cache.default' => 'array',
            'queue.default' => 'sync',
            'session.driver' => 'array',
            'mail.default' => 'array',
        ]);
        Http::preventStrayRequests();
        Mail::fake();
        Notification::fake();
        ($scenario->fixture)($input);
        [$traceId, $result] = self::record($scenario, $input, $name);
        if (!$traceId) {
            throw new \RuntimeException('TraceLens could not persist the recording');
        }
        $json = json_encode(['trace_id' => $traceId, 'result' => $result], JSON_THROW_ON_ERROR);
        if (file_put_contents($resultFile, $json, LOCK_EX) === false) {
            throw new \RuntimeException('Could not write scenario result');
        }
        $this->line($traceId);
        return self::SUCCESS;
    }
}
