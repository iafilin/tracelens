<?php
declare(strict_types=1);

namespace TraceLens\Laravel;

use Illuminate\Support\ServiceProvider;

final class TraceLensServiceProvider extends ServiceProvider
{
    public function boot(): void
    {
        $this->publishes([__DIR__.'/../config/tracelens.php' => config_path('tracelens.php')], 'tracelens');
        if ($this->app->runningInConsole()) {
            $this->commands([RunScenario::class, ExportScenarios::class]);
        }
    }
}
