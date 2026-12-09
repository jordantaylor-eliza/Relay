FROM docker.io/library/ubuntu:24.04@sha256:168a88cc61bdd95c8f871e3903d4e0a525e340c2b28a70dadd6d1503ecc7c391

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY relay /usr/local/bin/relay

USER 65532:65532
ENTRYPOINT ["/usr/local/bin/relay"]
CMD ["mcp", "--http"]
