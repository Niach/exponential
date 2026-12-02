# The stock Electric image with its Debian packages upgraded, nothing else.
#
#   ghcr.io/niach/exponential-electric:<ELECTRIC_VERSION>-p<PATCH>
#
# Why: electricsql/electric:1.8.1 (the newest upstream release) ships a
# Debian 12 base frozen at its build date; image scans flag criticals in
# packages Debian has since fixed (libbrotli, openssl, zlib, pcre2, pam …).
# This image is `FROM` that exact release, pinned by digest, plus
# `apt-get upgrade`: the same Electric release, entrypoint, workdir (/app),
# user (root) and storage layout (/app/persistent), so it is a drop-in in
# BOTH directions. The Erlang/OTP + Elixir runtime is bundled in Electric's
# release, not a Debian package: only a new upstream release moves it.
#
# PATCH counts rebuilds of one Electric version. Bump it to ship newer Debian
# fixes (build-electric.yml never overwrites a published `-p<n>` tag), and
# reset it to 1 with a new ELECTRIC_VERSION + digest.
ARG ELECTRIC_VERSION=1.8.1
ARG ELECTRIC_DIGEST=sha256:efb6fa43859d67cb8c73439e0c8bc0f7a3daa467500fb06f2a924bcb2070c139
ARG PATCH=1

FROM electricsql/electric:${ELECTRIC_VERSION}@${ELECTRIC_DIGEST}
RUN apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get -y upgrade \
 && apt-get clean \
 && rm -rf /var/lib/apt/lists/*
