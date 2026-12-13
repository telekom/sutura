#!/usr/bin/env bash
set -euo pipefail

# Reuse the live venue's provisioning and teardown. This smoke runs the packaged binary.
fixture_dir=
# shellcheck source=/dev/null
source <(sed '/^nix shell /,$d' nix/entropy-live.sh)
: "${fixture_dir:?the live venue did not initialize a fixture directory}"
preview_container=
finish() {
  local status=$?
  if [ -n "$preview_container" ]; then
    if [ "$status" -ne 0 ]; then docker logs "$preview_container" >&2 || true; fi
    docker rm -f "$preview_container" >/dev/null || true
  fi
  cleanup
}
trap finish EXIT

nix shell --inputs-from . nixpkgs#duckdb --command duckdb "$fixture_dir/warehouse.duckdb" \
  -c "CREATE TABLE fct_subscription_monthly AS SELECT DATE '2026-06-01' AS month, 202121 AS mrr_cents, 'active' AS status;"
preview_token=$(openssl rand -hex 32)
printf '::add-mask::%s\n' "$preview_token"
cat > "$fixture_dir/base.yaml" <<YAML
server:
  host: "127.0.0.1"
  port: 18765
security:
  identity: single-user
  single_user_because: disposable preview fixture
  access_token: "$preview_token"
catalogs:
  - name: entropy
    kind: entropy
    version: preview
    audience: open
    endpoint: "$SUTURA_ENTROPY_TEST_ENDPOINT"
    api_key_file: /fixture/api-key
    metric_property: sutura_metrics
    bindings:
      - match: { type: duckdb, database: warehouse }
        source: warehouse
prompt:
  list_physical_schema: true
sources:
  warehouse:
    kind: duckdb
    database_file: /fixture/warehouse.duckdb
    posture: shared-service-user
YAML
chmod 755 "$fixture_dir"
chmod 644 "$fixture_dir/base.yaml" "$fixture_dir/api-key" "$fixture_dir/warehouse.duckdb"
preview_container=$(docker run --detach --network host --user 65532:65532 \
  --mount "type=bind,source=$fixture_dir,target=/fixture,readonly" \
  --env SUTURA_CONFIG_DIR=/fixture sutura:latest serve)

for attempt in $(seq 1 60); do
  if curl --silent --fail --max-time 2 http://127.0.0.1:18765/health >/dev/null; then break; fi
  if [ "$attempt" -eq 60 ]; then exit 1; fi
  sleep 1
done
get_preview() {
  curl --silent --show-error --fail-with-body --max-time 15 \
    --config <(printf 'header = "Authorization: Bearer %s"\n' "$preview_token") "$@"
}
query_reply="$fixture_dir/query.json"
if ! get_preview -H 'Content-Type: application/json' \
  --data '{"metrics":["recurring_revenue"],"grain":"month","range":{"start":"2026-06-01","end":"2026-07-01"}}' \
  http://127.0.0.1:18765/v1/query > "$query_reply"; then
  cat "$query_reply" >&2
  exit 1
fi
jq -e '.rows == [["2026-06-01","202121"]]' "$query_reply"
get_preview 'http://127.0.0.1:18765/v1/catalog?model=standalone_orders' |
  jq -e '.discovery_model.dataset == "standalone_orders" and .discovery_model.columns[0].name == "order_id"'
