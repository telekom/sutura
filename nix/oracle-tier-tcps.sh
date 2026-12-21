#!/bin/bash
# A start-up script of the compose `oracle` service: adds a TCPS listener on 2484 over the wallet
# `nix/oracle-tier-tls.sh` wrote and the service mounts at /opt/oracle/tls, then checks that the
# image still has no configurable OAuth 2.0 provider. The image's healthcheck holds until this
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
# provider), which Oracle's Deep Data Security guide lists as new in 23.26.4. The pinned image is
# 23.26.3, where the `oracle-tier` venue saw `ORA-00096`. Only an accepted value fails this script
# (an error is whatever this image answers, and the 18c image of `nix/oracle-legacy-probe.sh` runs
# this script too), so the `oracle-tier` job goes red in the change that moves the pin to an image
# that accepts it. The tier configures no identity provider, so no cell here shows a database
# trusting a token.
answer=$(echo 'ALTER SYSTEM SET identity_provider_type = OAUTH2 SCOPE = MEMORY;' | sqlplus -s / as sysdba)
case "$answer" in
  *'System altered'*)
    echo 'ALTER SYSTEM SET identity_provider_type = NONE SCOPE = MEMORY;' | sqlplus -s / as sysdba > /dev/null
    echo "oracle-tier-tcps: this image accepts the OAUTH2 identity provider type" >&2
    echo "oracle-tier-tcps: update docs/integrations/data-systems/oracle.md and decide whether to build a cell for it" >&2
    exit 1
    ;;
  *)
    echo "oracle-tier-tcps: identity_provider_type does not accept OAUTH2: $(printf '%s' "$answer" | grep -m1 'ORA-' || true)"
    ;;
esac
