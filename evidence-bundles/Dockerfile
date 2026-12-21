# One-command cold check in a fresh container:
#
#   docker build -f evidence-bundles/Dockerfile -t tess-cold-check .
#   docker run --rm --network none tess-cold-check
#
# The same command runs on the host: bash evidence-bundles/cold-check.sh
# The check needs no network (the bundle carries the data tables), so the
# run is done with --network none. numpy and scipy are installed only so
# the optional Sector 86 control can run instead of being COULD NOT CHECK.
FROM python:3.12-slim@sha256:d348349087e79cfc52b4a3eda389c62ff9cee8f71f01cafb9e0f4e3e7eb70c14 # python:3.12-slim

RUN apt-get update \
 && apt-get install -y --no-install-recommends unzip \
 && rm -rf /var/lib/apt/lists/* \
 && pip install --no-cache-dir numpy scipy

WORKDIR /work
COPY evidence-bundles/ evidence-bundles/

CMD ["bash", "evidence-bundles/cold-check.sh"]
