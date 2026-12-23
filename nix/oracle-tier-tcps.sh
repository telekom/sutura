#!/bin/bash
# A start-up script of the compose `oracle` service: adds a TCPS listener on 2484 over the wallet
# `nix/oracle-tier-tls.sh` wrote and the service mounts at /opt/oracle/tls, then checks the
# image's answer to `identity_provider_type = OAUTH2`. The image's healthcheck holds until this
# returns, and a failure here stops the container, so a healthy tier serves TCPS.
set -euo pipefail

if [ ! -s /opt/oracle/tls/cwallet.sso ]; then
  echo "oracle-tier-tcps: no wallet at /opt/oracle/tls - run \`just dev-up-oracle\`, which writes it" >&2
  exit 1
fi
admin="${ORACLE_BASE_HOME}/network/admin"
wallet='WALLET_LOCATION = (SOURCE = (METHOD = FILE)(METHOD_DATA = (DIRECTORY = /opt/oracle/tls)))
SSL_CLIENT_AUTHENTICATION = FALSE'
cat > "$admin/listener.ora" <<ORA
LISTENER =
  (DESCRIPTION_LIST =
    (DESCRIPTION = (ADDRESS = (PROTOCOL = IPC)(KEY = EXTPROC_FOR_${ORACLE_SID})))
    (DESCRIPTION = (ADDRESS = (PROTOCOL = TCP)(HOST=)(PORT = 1521)))
    (DESCRIPTION = (ADDRESS = (PROTOCOL = TCPS)(HOST=)(PORT = 2484)))
  )

DEFAULT_SERVICE_LISTENER = ${ORACLE_SID}
$wallet
ORA
grep -q '^WALLET_LOCATION' "$admin/sqlnet.ora" || printf '%s\n' "$wallet" >> "$admin/sqlnet.ora"
# `lsnrctl reload` keeps the endpoints the listener started with, so a new address needs a restart.
lsnrctl stop
lsnrctl start
echo 'ALTER SYSTEM REGISTER;' | sqlplus -s / as sysdba

# `identity_provider_type = OAUTH2` is the configurable OAuth 2.0 provider (Keycloak is its first
# provider), which Oracle's Deep Data Security guide lists as new in 23.26.4. Run 51036029746
# (job `qa / suite (oracle-tier)`, `Oracle AI Database 26ai Free Release 23.26.4.0.0`; red, because the earlier check here exited 1 on purpose) showed the
# 23.26.4 image accepting the value. That shows only that the parameter takes the value: the tier
# configures no identity provider, so no run shows a database validating a token.
#
# The compose service sets `SUTURA_ORACLE_EXPECT_OAUTH2=1`. Then this script fails the tier unless
# the database answers `System altered`, so an image that stops accepting the value is noticed.
# Without the variable the answer is only printed: `multi-node-oracle` runs this script on a 23.26.3
# image, which answers ORA-00096, and the 18c image of `nix/oracle-legacy-probe.sh` runs it too.
# The parameter is set back to NONE at once.
cell="the cell a_keycloak_subjects_token_is_not_refused_as_an_end_user_context (crates/sutura-exec-oracle/src/tests/keycloak.rs) is not run: neither oracle-acceptance filter (nix/oracle-native.just, flake.nix) selects it, and no venue sets SUTURA_ORACLE_KEYCLOAK_TOKEN"
answer=$(echo 'ALTER SYSTEM SET identity_provider_type = OAUTH2 SCOPE = MEMORY;' | sqlplus -s / as sysdba)
case "$answer" in
  *'System altered'*)
    echo 'ALTER SYSTEM SET identity_provider_type = NONE SCOPE = MEMORY;' | sqlplus -s / as sysdba > /dev/null
    echo "oracle-tier-tcps: this image accepts the OAUTH2 identity provider type; $cell"
    ;;
  *)
    problem="identity_provider_type does not accept OAUTH2: $(printf '%s' "$answer" | grep -m1 'ORA-' || true)"
    if [ "${SUTURA_ORACLE_EXPECT_OAUTH2:-0}" = 1 ]; then
      echo "oracle-tier-tcps: $problem" >&2
      echo "oracle-tier-tcps: $cell" >&2
      echo "oracle-tier-tcps: update docs/integrations/data-systems/oracle.md, docs/adr/0008-a-credential-per-leg-for-the-calling-subject.md and docs/where-identity-is-proven.md" >&2
      exit 1
    fi
    echo "oracle-tier-tcps: $problem"
    ;;
esac
