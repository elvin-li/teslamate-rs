ARG BUILD_FROM=ghcr.io/home-assistant/amd64-base:3.21
ARG BINARY_IMAGE=ghcr.io/elvin-li/teslamate-rs:latest

FROM ${BINARY_IMAGE} AS binary
FROM ${BUILD_FROM}

RUN apk add --no-cache \
    ca-certificates \
    tzdata \
    postgresql17 \
    postgresql17-contrib \
    postgresql17-client \
    su-exec

COPY --from=binary /usr/local/bin/teslamate-rs /usr/local/bin/teslamate-rs
COPY rootfs/run.sh /run.sh
RUN chmod a+x /run.sh

CMD ["/run.sh"]
