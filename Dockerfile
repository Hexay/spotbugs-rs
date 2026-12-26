# Built by .github/workflows/release.yml, which puts the static executables into docker/.
#   docker run --rm -v "$PWD:/work" ghcr.io/hexay/spotbugs-rs -textui app.jar
FROM eclipse-temurin:17-jre
ARG TARGETARCH
COPY docker/spotbugs-$TARGETARCH /usr/local/bin/spotbugs
WORKDIR /work
ENTRYPOINT ["spotbugs"]
