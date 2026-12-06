<?php
declare(strict_types=1);

namespace TraceLens\Laravel;

use Illuminate\Console\Command;

final class ExportScenarios extends Command
{
    protected $signature = 'tracelens:export {--sail : Execute scenarios through Docker Compose}';
    protected $description = 'Export registered scenario inputs to tracelens.json';

    public function handle(): int
    {
        $registry = ['runtime' => $this->option('sail') ? 'sail' : 'local', 'service' => 'laravel.test', 'container_root' => '/var/www/html', 'scenarios' => []];
        foreach (config('tracelens.scenarios', []) as $name => $scenario) {
            if (!$scenario instanceof Scenario) {
                throw new \InvalidArgumentException("Invalid scenario {$name}");
            }
            $registry['scenarios'][$name] = [
                'program' => 'php', 'args' => ['artisan', 'tracelens:run', $name], 'inputs' => $scenario->inputs,
            ];
        }
        $path = base_path('tracelens.json');
        if (file_put_contents($path, json_encode($registry, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES | JSON_THROW_ON_ERROR)."\n", LOCK_EX) === false) {
            throw new \RuntimeException('Cannot write tracelens.json');
        }
        $this->line($path);
        return self::SUCCESS;
    }
}
