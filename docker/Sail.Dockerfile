ARG SAIL_IMAGE=sail-8.4/app
ARG TRACELENS_IMAGE=tracelens:php84
FROM ${TRACELENS_IMAGE} AS tracelens
FROM ${SAIL_IMAGE}
USER root
RUN php -r 'if (PHP_MAJOR_VERSION !== 8 || PHP_MINOR_VERSION !== 4 || PHP_ZTS) { fwrite(STDERR, "TraceLens requires PHP 8.4 NTS\n"); exit(1); }'
COPY --from=tracelens /opt/tracelens/tracelens.so /tmp/tracelens.so
COPY --from=tracelens /usr/local/bin/tracelens /usr/local/bin/tracelens
RUN cp /tmp/tracelens.so "$(php -r 'echo ini_get("extension_dir");')" \
    && rm /tmp/tracelens.so \
    && mkdir -p /etc/php/8.4/cli/conf.d /etc/php/8.4/fpm/conf.d
COPY docker/tracelens.ini /etc/php/8.4/cli/conf.d/99-tracelens.ini
COPY docker/tracelens.ini /etc/php/8.4/fpm/conf.d/99-tracelens.ini
