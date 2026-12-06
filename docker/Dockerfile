FROM php:8.4.27-cli AS php
FROM rust:1-bookworm AS rust
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY web ./web
COPY packages ./packages
RUN cargo build --locked --release && cargo test --locked
COPY --from=php /usr/local/include/php /usr/local/include/php
COPY --from=php /usr/local/bin/php-config /usr/local/bin/php-config
COPY extension/tracelens.c extension/tracelens.c
# Build the bridge against an older glibc so the artifact also loads in Ubuntu Sail.
RUN cc -std=gnu11 -shared -fPIC -O2 -DCOMPILE_DL_TRACELENS=1 \
    $(php-config --includes) extension/tracelens.c target/release/libtracelens_core.a \
    -ldl -lpthread -lm -o tracelens.so

FROM php AS extension
LABEL org.opencontainers.image.source="https://github.com/iafilin/tracelens"
COPY --from=rust /build/tracelens.so /opt/tracelens/tracelens.so
COPY --from=rust /build/target/release/tracelens /usr/local/bin/tracelens
COPY --from=composer:2 /usr/bin/composer /usr/local/bin/composer
RUN cp /opt/tracelens/tracelens.so "$(php-config --extension-dir)/tracelens.so"
COPY docker/tracelens.ini /usr/local/etc/php/conf.d/99-tracelens.ini
WORKDIR /app

FROM extension AS test
COPY . /app
RUN php tests/native.php && tracelens doctor
