# Assemble the same widget that ships in each verified Linux download.
FROM ubuntu:24.04@sha256:541f4bc68ba6724c7bbf055e3f8e9fd1be134f690a5521a22e7904249ed82f09
ARG TARGETARCH
COPY --chmod=0755 ${TARGETARCH}/purr-top-widget /usr/local/bin/purr-top-widget
COPY LICENSE /usr/share/doc/purr-top-widget/copyright
LABEL org.opencontainers.image.source="https://github.com/BeeGass/purr-top" \
      org.opencontainers.image.description="Read-only purr queue for desktop bars and headless clients" \
      org.opencontainers.image.licenses="MIT"
ENV HOME=/tmp
USER 65534:65534
ENTRYPOINT ["/usr/local/bin/purr-top-widget"]
CMD ["--backend", "mock", "--format", "tooltip", "--once"]
