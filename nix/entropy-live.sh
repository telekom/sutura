#!/usr/bin/env bash
# Provision a disposable marketplace and use the same served query fixture as the loopback test.
set -euo pipefail

umask 077
fixture_dir=$(mktemp -d "$RUNNER_TEMP/sutura-entropy.XXXXXXXX")
fixture_key=$(openssl rand -hex 32)
database_password=$(openssl rand -hex 24)
printf '::add-mask::%s\n' "$fixture_key" "$database_password"
printf '%s\n' "$fixture_key" > "$fixture_dir/api-key"
network=
database=
marketplace=
cleanup() {
  if [ -n "$marketplace" ]; then docker rm -f -v "$marketplace" >/dev/null || true; fi
  if [ -n "$database" ]; then docker rm -f -v "$database" >/dev/null || true; fi
  if [ -n "$network" ]; then docker network rm "$network" >/dev/null || true; fi
  rm -rf -- "$fixture_dir"
}
trap cleanup EXIT
network=$(docker network create "sutura-entropy-${fixture_dir##*.}")

database=$(docker run --detach --network "$network" --network-alias database \
  --env "POSTGRES_PASSWORD=$database_password" \
  pgvector/pgvector:pg16@sha256:e6d8e5e37ceb25639628e11ca011b90ff6f2b7beb9c2698b2575f3b0038a4c30)
for attempt in $(seq 1 60); do
  if docker exec "$database" pg_isready -U postgres >/dev/null 2>&1; then break; fi
  if [ "$attempt" -eq 60 ]; then echo "Entropy database did not start" >&2; exit 1; fi
  sleep 2
done

marketplace=$(docker run --detach --network "$network" --publish "127.0.0.1::8080" \
  --env APPLICATION_BOOTSTRAP_ORGANIZATION=sutura-fixture \
  --env APPLICATION_BOOTSTRAP_ADMIN_EMAIL=user@example.com \
  --env "APPLICATION_BOOTSTRAP_ADMIN_PASSWORD=$(openssl rand -hex 24)" \
  --env "APPLICATION_BOOTSTRAP_ORGANIZATION_API_KEY=$fixture_key" \
  --env APPLICATION_HOST_WEB=http://127.0.0.1 \
  --env SPRING_DATASOURCE_URL=jdbc:postgresql://database:5432/postgres \
  --env SPRING_DATASOURCE_USERNAME=postgres \
  --env "SPRING_DATASOURCE_PASSWORD=$database_password" \
  entropydata/entropy-data-ce:2.1.15@sha256:aaa97e6018f056a86d6ee71913d4c8df664e62738b4a083b3b97b341109b2db1)

SUTURA_ENTROPY_TEST_ENDPOINT="http://$(docker port "$marketplace" 8080/tcp)"
export SUTURA_ENTROPY_TEST_ENDPOINT
export SUTURA_ENTROPY_TEST_KEY_FILE="$fixture_dir/api-key"

request() {
  curl --silent --show-error --fail-with-body --max-time 10 \
    --config <(printf 'header = "x-api-key: %s"\n' "$fixture_key") "$@"
}
for attempt in $(seq 1 90); do
  if request "$SUTURA_ENTROPY_TEST_ENDPOINT/api/teams" >/dev/null 2>&1; then break; fi
  if [ "$attempt" -eq 90 ]; then echo "Entropy marketplace did not accept the bootstrap key" >&2; exit 1; fi
  sleep 2
done

seed() {
  local resource=$1
  shift
  request --request PUT --header 'Content-Type: application/json' "$@" \
    "$SUTURA_ENTROPY_TEST_ENDPOINT/api/$resource" >/dev/null
}
seed teams/fixture-team --data '{"id":"fixture-team","name":"Fixture team","type":"Team"}'
seed datacontracts/monthly --data-binary @crates/sutura-cli/tests/fixtures/entropy/contract.json
seed datacontracts/standalone --data-binary @crates/sutura-cli/tests/fixtures/entropy/standalone-contract.json
# The API reads resolved servers, while ODPS 1.0 writes server metadata via the contract.
jq 'del(.owner, .outputPorts[].server) | .status = "active" | .outputPorts[].version = "1.0.0"' \
  crates/sutura-cli/tests/fixtures/entropy/product.json > "$fixture_dir/product.json"
seed dataproducts/subscriptions --data-binary "@$fixture_dir/product.json"

nix shell --inputs-from . nixpkgs#just nixpkgs#devenv --command \
  devenv shell just test 'test(entropy_serves_a_certified_metric_over_the_bound_database)'
