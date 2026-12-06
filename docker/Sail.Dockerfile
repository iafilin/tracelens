ARG SAIL_IMAGE=sail-8.4/app
FROM tracelens:php84 AS tracelens
FROM ${SAIL_IMAGE}
USER root
COPY --from=tracelens /opt/tracelens/tracelens.so /tmp/tracelens.so
COPY --from=tracelens /usr/local/bin/tracelens /usr/local/bin/tracelens
RUN cp /tmp/tracelens.so "$(php -r 'echo ini_get("extension_dir");')" \
    && rm /tmp/tracelens.so \
    && mkdir -p /etc/php/8.4/cli/conf.d /etc/php/8.4/fpm/conf.d
COPY docker/tracelens.ini /etc/php/8.4/cli/conf.d/99-tracelens.ini
COPY docker/tracelens.ini /etc/php/8.4/fpm/conf.d/99-tracelens.ini
