# Hyphos — SPDX-License-Identifier: Apache-2.0
# Serve One Version of the Documentation Site; the `site` Build Context Is sites/docs.
FROM caddy:2-alpine@sha256:003a97808e781aa9f7e75cc2f43d34d461099031faf5e20faefb9f61126836f0
ARG REVISION
LABEL org.opencontainers.image.source="https://github.com/stokker-technologies/hyphos" \
      org.opencontainers.image.revision="${REVISION}"
COPY --from=site Caddyfile /etc/caddy/Caddyfile
COPY . /srv/
USER 65532:65532
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=3s CMD ["wget", "--quiet", "--spider", "http://127.0.0.1:8080/healthz"]
