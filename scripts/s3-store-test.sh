#!/usr/bin/env bash
# Runs the S3 client against a real S3 store. With nothing set, that is MinIO's public
# playground (play.min.io), with the keys that MinIO publishes for everybody to try it with:
# they are no secret. The tests that run everywhere use a little store of our own; this one says
# whether a real one understands the client too, over HTTPS with a certificate that the
# computer's own store vouches for.
#
# The test makes a bucket of its own (catamaran-test-…), fills it with a folder of small files and
# one of 20 MB that goes in parts, renames, downloads, compares, and deletes all of it again.
#
#   scripts/s3-store-test.sh
#   CATAMARAN_S3_SERVER=s3.eu-central-1.amazonaws.com CATAMARAN_S3_KEY=… CATAMARAN_S3_SECRET=… scripts/s3-store-test.sh
#   (also CATAMARAN_S3_REGION, and CATAMARAN_S3_HTTP=1 for a store without TLS, with host:port)
set -euo pipefail
cd "$(dirname "$0")/../src-tauri"

if [ -z "${CATAMARAN_S3_SERVER:-}" ]; then
  export CATAMARAN_S3_SERVER=play.min.io
  export CATAMARAN_S3_KEY=Q3AM3UQ867SPQQA43P2F
  export CATAMARAN_S3_SECRET=zuf+tfteSlswRu7BJ86wekitnifILbZam1KYY3TG
fi
echo "--- S3 against $CATAMARAN_S3_SERVER"
cargo test -p catamaran-core --test s3 -- --ignored --nocapture a_real_store
