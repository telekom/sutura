{{/*
Naming, common labels, and the render-time guards that mirror `Settings::refusals` and
`Settings::query_surface_refusals` - `crates/sutura-config/src/settings.rs` - close enough to catch a broken values file before
`kubectl apply` does. These are a chart-side heuristic, not the binary's own check: the
binary's refusal is the one that actually runs, and it sees the fully layered settings tree
this chart cannot evaluate (a Secret's contents, an environment-specific override file).
*/}}

{{- define "sutura.name" -}}
{{- default .Chart.Name .Values.nameOverride | trunc 63 | trimSuffix "-" -}}
{{- end -}}

{{- define "sutura.fullname" -}}
{{- printf "%s" .Release.Name | trunc 63 | trimSuffix "-" -}}
{{- end -}}

{{- define "sutura.labels" -}}
app.kubernetes.io/name: {{ include "sutura.name" . }}
helm.sh/chart: {{ printf "%s-%s" .Chart.Name .Chart.Version }}
app.kubernetes.io/instance: {{ .Release.Name }}
app.kubernetes.io/version: {{ .Values.image.tag | default .Chart.AppVersion | quote }}
app.kubernetes.io/managed-by: {{ .Release.Service }}
{{- end -}}

{{- define "sutura.selectorLabels" -}}
app.kubernetes.io/name: {{ include "sutura.name" . }}
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end -}}

{{- define "sutura.serviceAccountName" -}}
{{- if .Values.serviceAccount.create -}}
{{- default (include "sutura.fullname" .) .Values.serviceAccount.name -}}
{{- else -}}
{{- required "serviceAccount.name is required when serviceAccount.create is false" .Values.serviceAccount.name -}}
{{- end -}}
{{- end -}}

{{/*
The container's own env entries. `sutura.requireOffHostPosture` reads their names, so an `extraEnv`
entry the binary would read as one of them is refused against the list the Deployment renders.
*/}}
{{- define "sutura.env" -}}
- name: {{ "SUTURA_ENVIRONMENT" }}
  value: {{ .Values.environment | quote }}
- name: SUTURA_CONFIG_DIR
  value: /etc/sutura/config
# Always off-host from this process's own point of view: the Service targets
# the pod, never the loopback-only embedded default.
- name: SUTURA__SERVER__HOST
  value: "0.0.0.0"
- name: SUTURA__SERVER__PORT
  value: {{ .Values.service.port | quote }}
- name: SUTURA__RATE_LIMIT__ENABLED
  value: {{ .Values.rateLimit.enabled | quote }}
{{- if .Values.security.accessToken.secretName }}
- name: SUTURA__SECURITY__ACCESS_TOKEN
  valueFrom:
    secretKeyRef:
      name: {{ .Values.security.accessToken.secretName }}
      key: {{ .Values.security.accessToken.secretKey }}
{{- end }}
{{- if .Values.security.metricsToken.secretName }}
- name: SUTURA__SECURITY__METRICS_TOKEN
  valueFrom:
    secretKeyRef:
      name: {{ .Values.security.metricsToken.secretName }}
      key: {{ .Values.security.metricsToken.secretKey }}
{{- end }}
{{- if .Values.workerPool.enabled }}
{{ include "sutura.nodeTls" . }}
# The Service names every serving pod alike; the pod's own address after `#` is where a worker
# answers this one.
- name: POD_IP
  valueFrom:
    fieldRef:
      fieldPath: status.podIP
- name: SUTURA__SERVER__NODES__OWN
  value: {{ printf "https://%s.%s.svc:%v#$(POD_IP)" (include "sutura.fullname" .) .Release.Namespace .Values.service.port | quote }}
{{- else if .Values.tls.enabled }}
- name: SUTURA__SECURITY__TLS_TERMINATION
  value: "in-process"
- name: SUTURA__SERVER__TLS_CERTIFICATE
  value: /etc/sutura/tls/tls.crt
- name: SUTURA__SERVER__TLS_KEY
  value: /etc/sutura/tls/tls.key
{{- else if .Values.security.tlsTermination }}
- name: SUTURA__SECURITY__TLS_TERMINATION
  value: {{ .Values.security.tlsTermination | quote }}
{{- end }}
{{- if .Values.security.inbound.keySetSecretName }}
- name: SUTURA__SECURITY__INBOUND__KEY_SET_FILE
  value: /etc/sutura/inbound-keys/{{ .Values.security.inbound.keySetSecretKey }}
{{- end }}
{{- $engineWorkerThreads := include "sutura.engineWorkerThreads" . }}
{{- if $engineWorkerThreads }}
- name: SUTURA__RUNTIME__ENGINE_WORKER_THREADS
  value: {{ $engineWorkerThreads | quote }}
{{- end }}
{{- $workingSetMaxBytes := include "sutura.workingSetMaxBytes" . }}
{{- if $workingSetMaxBytes }}
- name: SUTURA__RUNTIME__WORKING_SET_MAX_BYTES
  value: {{ $workingSetMaxBytes | quote }}
{{- end }}
{{- end -}}

{{/*
The bind is always off-host: this chart's Service targets the pod, so `server.host` is
always `0.0.0.0`, never the loopback-only embedded default. `Settings::refusals` therefore
always asks for a credential, a declared TLS termination, and an enabled rate limiter -
this fails the render rather than shipping a Deployment that crash-loops on the first refusal.

The credential is an access token or an inbound identity. Every verifier's `direct` mode refuses
an access token beside it, as does `behind-gateway` with a `transit_header` of `authorization`.
Maps merge across the environment and base files; lists replace and null erases, as in the binary. An `extraEnv` name the
binary reads under `security` is refused, because no guard here reads it: matched as the binary
matches it, in any letter case, after `SUTURA__` and before `__`, `.` or `[`. So is a name equal to one
`sutura.env` sets once both are lower-cased with `__` read as `.`; that also refuses a lower-case
`sutura_environment`, which the binary does not read, and does not refuse a `[n]` name such as
`SUTURA__SERVER[0]`, which replaces a whole section. A `security.inbound` block, or
`security.inbound.keySetSecretName`, with no mode, or a mode other than `direct` or `behind-gateway`, is refused as the binary
does. A header with a character outside ASCII letters, digits, `-` and `_`, or a configured token with
surrounding whitespace, is refused first as the binary does, so the sharing compare below sees only what the
binary folds.

With no inbound mode, `sutura serve` starts `/v1` only for a `single-user` deployment with no
`impersonation-at-source` source (`Settings::query_surface_refusals`). Those two guards come last,
so a values file that breaks an earlier rule still fails at that rule. The reading worker groups'
guard comes just before them, because it is a rule about the inbound mode.
*/}}
{{- define "sutura.requireOffHostPosture" -}}
{{- if not .Values.environment -}}
{{ fail "environment is required (SUTURA_ENVIRONMENT) - see values.yaml" }}
{{- end -}}
{{- if not (has .Values.environment (list "development" "test" "production")) -}}
{{ fail (printf "environment is %q: it must be exactly one of development, test, production, spelled as sutura names them (SUTURA_ENVIRONMENT and the config.environment file)" (toString .Values.environment)) }}
{{- end -}}
{{- if .Values.extraEnv -}}
{{- $chartKeys := list -}}
{{- range include "sutura.env" . | fromYamlArray -}}
{{- $chartKeys = append $chartKeys (lower .name | replace "__" ".") -}}
{{- end -}}
{{- range .Values.extraEnv -}}
{{- $name := lower (toString .name) -}}
{{- if regexMatch `^sutura__security(__|\.|\[)` $name -}}
{{ fail (printf "extraEnv sets %s: sutura reads it as a security setting and no guard in this chart reads it, so it could change the posture sutura starts with unseen - set it in config.environment, or with security.accessToken, security.metricsToken or security.inbound.keySetSecretName" .name) }}
{{- end -}}
{{- if has (replace "__" "." $name) $chartKeys -}}
{{ fail (printf "extraEnv sets %s: sutura reads it as a variable this chart sets itself, so it could override a value the chart's guards read - set it through the chart's own values or config.environment" .name) }}
{{- end -}}
{{- end -}}
{{- end -}}
{{- $base := .Values.config.base | default dict -}}
{{- $env := .Values.config.environment | default dict -}}
{{- $resolved := include "sutura.resolvedInbound" . | fromJson -}}
{{- $inbound := get $resolved "inbound" -}}
{{- $inboundBlock := or .Values.security.inbound.keySetSecretName (hasKey $resolved "inbound") -}}
{{- $entries := list -}}
{{- if kindIs "map" $inbound -}}
{{- $entries = list $inbound -}}
{{- else if kindIs "slice" $inbound -}}
{{- if not $inbound -}}
{{ fail "security.inbound is an empty list: declare at least one verifier (SettingsError::InboundListEmpty)" }}
{{- end -}}
{{- if .Values.security.inbound.keySetSecretName -}}
{{ fail "security.inbound.keySetSecretName sets one legacy inbound object: for a named verifier list, mount each key set with extraVolumes and extraVolumeMounts and set each entry's key_set_file" }}
{{- end -}}
{{- $entries = $inbound -}}
{{- end -}}
{{- $mode := "" -}}
{{- $configToken := dig "security" "access_token" (dig "security" "access_token" "" $base) $env | default "" | toString -}}
{{- $token := or .Values.security.accessToken.secretName $configToken -}}
{{- if ne $configToken (trim $configToken) -}}
{{ fail "security.access_token in config begins or ends with whitespace: sutura refuses to start with it, because no token can be read from it (SettingsError::AccessToken, InvalidAccessToken::Untrimmed) - remove the whitespace, or set the token from a Secret with security.accessToken.secretName" }}
{{- end -}}
{{- if and $inboundBlock (not $entries) -}}
{{ fail "security.inbound is declared (security.inbound.keySetSecretName, or a security.inbound block in config.base or config.environment) and no security.inbound.mode resolves: sutura refuses to start with it, because neither mode is safe to assume (SettingsError::InboundModeUndeclared) - set security.inbound.mode to `direct` or `behind-gateway`" }}
{{- end -}}
{{- range $entry := $entries -}}
{{- if not (kindIs "map" $entry) -}}
{{ fail "each security.inbound verifier must be an object" }}
{{- end -}}
{{- $mode = get $entry "mode" | default "" | toString | trim -}}
{{- $transit := get $entry "transit_header" | default "" | toString | trim -}}
{{- if not $mode -}}
{{ fail "security.inbound is declared (security.inbound.keySetSecretName, or a security.inbound block in config.base or config.environment) and no security.inbound.mode resolves: sutura refuses to start with it, because neither mode is safe to assume (SettingsError::InboundModeUndeclared) - set security.inbound.mode to `direct` or `behind-gateway`" }}
{{- end -}}
{{- if and $mode (not (has $mode (list "direct" "behind-gateway"))) -}}
{{ fail (printf "security.inbound.mode is %q: sutura refuses to start with it, and takes exactly `direct` or `behind-gateway` (SettingsError::InboundModeUnknown)" $mode) }}
{{- end -}}
{{- if and (eq $mode "behind-gateway") (not (regexMatch "^[A-Za-z0-9_-]*$" $transit)) -}}
{{ fail "security.inbound.transit_header holds a character a header name cannot: after trimming and ASCII case folding sutura accepts lower-case letters, digits, `-` and `_` only, and refuses to start otherwise (InvalidInboundValue::NotPermitted)" }}
{{- end -}}
{{- if and $token (eq $mode "direct") -}}
{{ fail "security.inbound.mode is `direct` and an access token is set (security.accessToken.secretName, or security.access_token in config): sutura refuses to start with both, because both are read from `authorization: Bearer` (Settings::refusals::DeploymentTokenSharesTheHeader) - remove the access token, or declare `behind-gateway` with a transit_header other than `authorization`" }}
{{- end -}}
{{- if and $token (eq $mode "behind-gateway") (eq (lower $transit) "authorization") -}}
{{ fail "security.inbound.mode is `behind-gateway` with security.inbound.transit_header `authorization` and an access token is set (security.accessToken.secretName, or security.access_token in config): sutura refuses to start with both, because the gateway's assertion and the access token are both read from `authorization: Bearer` (Settings::refusals::DeploymentTokenSharesTheHeader) - remove the access token, or sign the gateway's assertion into a header of its own" }}
{{- end -}}
{{- end -}}
{{- if not (or $token $mode) -}}
{{ fail "security.accessToken.secretName is required when config.base and config.environment set no security.inbound.mode: this chart's Service makes the pod reachable off-host, and sutura refuses to start there with neither security.access_token nor an inbound identity (Settings::refusals::AccessTokenRequired)" }}
{{- end -}}
{{- if not .Values.security.metricsToken.secretName -}}
{{ fail "security.metricsToken.secretName is required: this chart's Service makes the pod reachable off-host, and sutura refuses to start with no security.metrics_token there (Settings::refusals::MetricsTokenRequired)" }}
{{- end -}}
{{- $tlsDeclared := or .Values.tls.enabled (ne .Values.security.tlsTermination "") .Values.workerPool.enabled -}}
{{- if not $tlsDeclared -}}
{{ fail "set tls.enabled=true or security.tlsTermination (sidecar|ingress|in-process): sutura refuses to start off-host with security.tls_termination undeclared (Settings::refusals::TlsTerminationUndeclared)" }}
{{- end -}}
{{- if and .Values.tls.enabled (not .Values.tls.secretName) -}}
{{ fail "tls.enabled requires tls.secretName (a kubernetes.io/tls Secret)" }}
{{- end -}}
{{- include "sutura.requireReadingWorkerPosture" (dict "root" . "mode" $mode) -}}
{{- if not $mode -}}
{{- $identity := dig "security" "identity" (dig "security" "identity" "" $base) $env | default "" | toString | trim -}}
{{- if ne $identity "single-user" -}}
{{ fail "config.base and config.environment set no security.inbound.mode and security.identity is not single-user: sutura serve refuses to start /v1 with no inbound identity unless one user's own credentials run every query (Settings::query_surface_refusals::QuerySurfaceWithoutInboundIdentity) - set security.identity: single-user with a reason in security.single_user_because, or declare security.inbound" }}
{{- end -}}
{{- range $alias, $source := mergeOverwrite (deepCopy (dig "sources" (dict) $base)) (dig "sources" (dict) $env) -}}
{{- if eq (dig "posture" "" $source | toString | trim) "impersonation-at-source" -}}
{{ fail (printf "sources.%s is impersonation-at-source and config.base and config.environment set no security.inbound.mode: sutura serve refuses to start /v1 over a source that runs each query as a verified caller when no inbound identity verifies one (Settings::query_surface_refusals::QuerySurfaceOverAnImpersonatingSource) - declare security.inbound, or give the source another posture" $alias) }}
{{- end -}}
{{- end -}}
{{- end -}}
{{- end -}}

{{/*
The worker pool's own guards, outside the posture guard: no binary reads the issuer, and a TLS
setting beside the pool's would be dropped without a word, as the pool's node certificate replaces it.
*/}}
{{- define "sutura.requireWorkerPool" -}}
{{- if not .Values.workerPool.issuer.name -}}
{{ fail "workerPool.enabled requires workerPool.issuer.name: every node's certificate comes from that cert-manager issuer, and its CA certificate is the node authority" }}
{{- end -}}
{{- if or .Values.tls.enabled (not (has .Values.security.tlsTermination (list "" "in-process"))) -}}
{{ fail "workerPool.enabled ends TLS in each pod with its node certificate: set tls.enabled to false and security.tlsTermination to empty or in-process" }}
{{- end -}}
{{- if and (eq .Values.workerPool.issuer.kind "ClusterIssuer") (not .Values.workerPool.issuer.acknowledgeSharedIssuer) -}}
{{ fail "workerPool.issuer.kind is ClusterIssuer: any certificate this node authority signs is a node (github.com/telekom/sutura#1680 finding 5), and a ClusterIssuer can sign for every namespace in the cluster, not only this release - dedicate a namespaced Issuer to this release's node authority, or set workerPool.issuer.acknowledgeSharedIssuer: true to accept that any workload able to ask the ClusterIssuer for a certificate joins the node set" }}
{{- end -}}
{{- end -}}

{{/*
The nodes of this release that dial one another on the service port: the serving pods, the combining
workers and, once groups are declared, every group's reading workers. A stage's join input is read
from another node, so a policy that limited one group's readers to their own group would break a
question; the isolation between groups is on egress to network-backed sources and catalogs, not on
the node links.
*/}}
{{- define "sutura.nodePeers" -}}
{{- $name := include "sutura.name" . -}}
- podSelector:
    matchLabels:
      {{- include "sutura.selectorLabels" . | nindent 6 }}
- podSelector:
    matchLabels:
      app.kubernetes.io/name: {{ $name }}-worker
      app.kubernetes.io/instance: {{ .Release.Name }}
{{- if .Values.readingWorkers.groups }}
- podSelector:
    matchLabels:
      app.kubernetes.io/name: {{ $name }}-reading-worker
      app.kubernetes.io/instance: {{ .Release.Name }}
{{- end }}
{{- end -}}

{{/*
The reading worker groups' own guards, outside the posture guard: they read nothing the binary
reads from the serving pod's settings, so the worker pool's node certificate and the group's name
and catalog are the chart's to refuse.
*/}}
{{- define "sutura.requireReadingWorkers" -}}
{{- if not .Values.workerPool.enabled -}}
{{ fail "readingWorkers.groups requires workerPool.enabled: every reading worker's certificate comes from workerPool.issuer, and the serving pod names the groups beside the worker pool's own peer" }}
{{- end -}}
{{- $fullname := include "sutura.fullname" . -}}
{{- $base := $.Values.config.base | default dict -}}
{{- $env := $.Values.config.environment | default dict -}}
{{- $declared := mergeOverwrite (deepCopy (dig "sources" (dict) $base)) (dig "sources" (dict) $env) -}}
{{- range $group, $spec := .Values.readingWorkers.groups -}}
{{- if not (regexMatch "^[a-z0-9]([-a-z0-9]*[a-z0-9])?$" (toString $group)) -}}
{{ fail (printf "readingWorkers.groups names %q: a group name is a DNS label, lower-case letters, digits and `-`, beginning and ending with a letter or digit, because it names the group's Service" (toString $group)) }}
{{- end -}}
{{- if gt (len (printf "%s-reading-%s" $fullname $group)) 63 -}}
{{ fail (printf "readingWorkers.groups.%s makes the Service name %s-reading-%s longer than the 63 characters a DNS label allows - shorten the group name" $group $fullname $group) }}
{{- end -}}
{{- if not (kindIs "map" $spec) -}}
{{ fail (printf "readingWorkers.groups.%s is not a map: declare its sources and catalogs" $group) }}
{{- end -}}
{{- $catalogs := dig "catalogs" (list) $spec -}}
{{- if not (and (kindIs "slice" $catalogs) (gt (len $catalogs) 0)) -}}
{{ fail (printf "readingWorkers.groups.%s declares no catalogs: a reading worker certifies a leg against its own catalog before it reads, and sutura refuses to start one that declares none (NotFitToServe::ReadingWorkerWithoutCatalog) - list the catalogs in readingWorkers.groups.%s.catalogs" $group $group) }}
{{- end -}}
{{- if $.Values.networkPolicy.enabled -}}
{{- $egress := dig "egress" (list) $spec -}}
{{- $sources := dig "sources" (list) $spec -}}
{{- $networkSource := false -}}
{{- range $sources -}}
{{- $source := get $declared (toString .) | default dict -}}
{{- $kind := lower (toString (dig "kind" "" $source)) -}}
{{- if not (has $kind (list "files" "duckdb")) -}}
{{- $networkSource = true -}}
{{- end -}}
{{- end -}}
{{- $networkCatalog := false -}}
{{- range $catalogs -}}
{{- $kind := lower (toString (dig "kind" "" .)) -}}
{{- if not (has $kind (list "markdown" "okf" "datacontract")) -}}
{{- $networkCatalog = true -}}
{{- end -}}
{{- end -}}
{{- if and (or $networkSource $networkCatalog) (not (and (kindIs "slice" $egress) (gt (len $egress) 0))) -}}
{{ fail (printf "readingWorkers.groups.%s reads a network-backed source or catalog and declares no egress while networkPolicy.enabled is set: list each endpoint's address and port in readingWorkers.groups.%s.egress as {cidr, port}" $group $group) }}
{{- end -}}
{{- range $egress -}}
{{- if not (and (kindIs "map" .) (kindIs "string" (dig "cidr" nil .)) (regexMatch "^[0-9a-fA-F:.]+/[0-9]{1,3}$" (dig "cidr" "" .))) -}}
{{ fail (printf "readingWorkers.groups.%s.egress holds an entry without a `cidr` written as an address and prefix length, such as 192.0.2.10/32: %s" $group (toJson .)) }}
{{- end -}}
{{- if regexMatch "/0+$" .cidr -}}
{{ fail (printf "readingWorkers.groups.%s.egress names %s, which is every address: the group's policy exists to bound where its pods connect - name the source's own address, or leave networkPolicy.enabled unset" $group .cidr) }}
{{- end -}}
{{- $port := dig "port" nil . -}}
{{- $portNumeric := or (kindIs "float64" $port) (kindIs "int64" $port) (kindIs "int" $port) -}}
{{- if and $portNumeric (kindIs "float64" $port) (ne $port (float64 ($port | int))) -}}
{{ fail (printf "readingWorkers.groups.%s.egress entry %s has a `port` written with a fractional part: a port is a whole number between 1 and 65535" $group (toJson .)) }}
{{- end -}}
{{- if not (and $portNumeric (ge ($port | int) 1) (le ($port | int) 65535)) -}}
{{ fail (printf "readingWorkers.groups.%s.egress entry %s has no `port` between 1 and 65535 written as a number" $group (toJson .)) }}
{{- end -}}
{{- end -}}
{{- end -}}
{{- end -}}
{{- end -}}

{{/*
The reading worker groups against the serving pod's settings, mirroring what the binary refuses on
a serving node that names them under `server.nodes`: no inbound identity
(`NotFitToServe::ReadingNodeWithoutInboundIdentity`), a group naming no source
(`InvalidDeclaredNode::ReadingWorkerNamesNoSource`) and a source the deployment does not declare
(`NotFitToServe::DeclaredNodeReadsUndeclaredSource`). `.mode` is the resolved `security.inbound.mode`.
Not a guard on the group's own pod: its settings are built from these same sources, which this
guard has checked, and the chart-only rules are `sutura.requireReadingWorkers`.
*/}}
{{- define "sutura.requireReadingWorkerPosture" -}}
{{- $root := .root -}}
{{- if $root.Values.readingWorkers.groups -}}
{{- if not .mode -}}
{{ fail "readingWorkers.groups is set and config.base and config.environment set no security.inbound.mode: sutura refuses to start a serving node that names a reading worker for a source it declares with no security.inbound, because a lookup leg a reading worker reads is granted for a verified caller (NotFitToServe::ReadingNodeWithoutInboundIdentity) - declare security.inbound with mode `direct` or `behind-gateway`, or remove readingWorkers.groups" }}
{{- end -}}
{{- $base := $root.Values.config.base | default dict -}}
{{- $env := $root.Values.config.environment | default dict -}}
{{- $declared := mergeOverwrite (deepCopy (dig "sources" (dict) $base)) (dig "sources" (dict) $env) -}}
{{- range $group, $spec := $root.Values.readingWorkers.groups -}}
{{- $sources := dig "sources" (list) (ternary $spec (dict) (kindIs "map" $spec)) -}}
{{- if not (and (kindIs "slice" $sources) (gt (len $sources) 0)) -}}
{{ fail (printf "readingWorkers.groups.%s names no source: sutura refuses a `reading-worker` peer that names none (InvalidDeclaredNode::ReadingWorkerNamesNoSource), because it would read nothing - list the aliases it reads in readingWorkers.groups.%s.sources" $group $group) }}
{{- end -}}
{{- range $sources -}}
{{- if not (hasKey $declared (toString .)) -}}
{{ fail (printf "readingWorkers.groups.%s reads %q, which config.base and config.environment do not declare under `sources`: sutura refuses a node that names a reading worker for a source the deployment does not declare (NotFitToServe::DeclaredNodeReadsUndeclaredSource) - declare the source, or remove it from the group" $group (toString .)) }}
{{- end -}}
{{- end -}}
{{- end -}}
{{- end -}}
{{- end -}}

{{/*
The inbound declaration as the binary layers it: maps merge, other shapes replace, and null erases.
A JSON object wraps the map or list so Helm's map-only JSON reader preserves both shapes. The serving
guard and reading workers consume the same result.
*/}}
{{- define "sutura.resolvedInbound" -}}
{{- $securityEnv := dig "security" (dict) (.Values.config.environment | default dict) -}}
{{- $baseInbound := dig "security" "inbound" nil (.Values.config.base | default dict) -}}
{{- $inbound := $baseInbound -}}
{{- if hasKey $securityEnv "inbound" -}}
{{- $envInbound := get $securityEnv "inbound" -}}
{{- if and (kindIs "map" $baseInbound) (kindIs "map" $envInbound) -}}
{{- $inbound = mergeOverwrite (deepCopy $baseInbound) $envInbound -}}
{{- else -}}
{{- $inbound = $envInbound -}}
{{- end -}}
{{- end -}}
{{- if or (kindIs "map" $inbound) (kindIs "slice" $inbound) -}}
{{- toJson (dict "inbound" $inbound) -}}
{{- else -}}
{{- toJson (dict) -}}
{{- end -}}
{{- end -}}

{{/*
A reading worker group's settings file: the deployment's identity and inbound declaration, the
catalogs the group names, and the `sources` entries of the aliases the group reads - never another
alias's. Sources are layered like the binary does, the environment file over `base.yaml`. Nothing
else reaches it except the shared Google destinations and outbound trust needed to read them.
`.root` is the release, `.group` the group's values.
*/}}
{{- define "sutura.readingWorkerSettings" -}}
{{- $root := .root -}}
{{- $base := $root.Values.config.base | default dict -}}
{{- $env := $root.Values.config.environment | default dict -}}
{{- $declared := mergeOverwrite (deepCopy (dig "sources" (dict) $base)) (dig "sources" (dict) $env) -}}
{{- $sources := dict -}}
{{- range .group.sources -}}
{{- if hasKey $declared (toString .) -}}
{{- $_ := set $sources (toString .) (get $declared (toString .)) -}}
{{- end -}}
{{- end -}}
{{- $security := dict -}}
{{- with dig "security" "identity" (dig "security" "identity" "" $base) $env -}}
{{- $_ := set $security "identity" . -}}
{{- end -}}
{{- with dig "security" "single_user_because" (dig "security" "single_user_because" "" $base) $env -}}
{{- $_ := set $security "single_user_because" . -}}
{{- end -}}
{{- $resolved := include "sutura.resolvedInbound" $root | fromJson -}}
{{- if hasKey $resolved "inbound" -}}
{{- $_ := set $security "inbound" (get $resolved "inbound") -}}
{{- end -}}
{{- $settings := dict "catalogs" .group.catalogs "security" $security "sources" $sources -}}
{{- $outbound := mergeOverwrite (deepCopy (dig "security" "outbound" (dict) $base)) (dig "security" "outbound" (dict) $env) -}}
{{- with $outbound }}{{ $_ := set $security "outbound" . }}{{ end -}}
{{- $google := mergeOverwrite (deepCopy (dig "google_endpoints" (dict) $base)) (dig "google_endpoints" (dict) $env) -}}
{{- with $google }}{{ $_ := set $settings "google_endpoints" . }}{{ end -}}
{{- toYaml $settings -}}
{{- end -}}

{{/*
TLS in the pod from its node certificate, which also makes the node identity.
*/}}
{{- define "sutura.nodeTls" -}}
- name: SUTURA__SECURITY__TLS_TERMINATION
  value: "in-process"
- name: SUTURA__SERVER__TLS_CERTIFICATE
  value: /etc/sutura/node/tls.crt
- name: SUTURA__SERVER__TLS_KEY
  value: /etc/sutura/node/tls.key
- name: SUTURA__SERVER__TLS_NODE_AUTHORITY
  value: /etc/sutura/node/ca.crt
{{- end -}}

{{/*
A pod's node certificate from cert-manager's CSI driver, for the service name in `name`. The driver
issues it as the pod starts and renews it in place; sutura reads it once, at start. `.usages`
overrides the default key usages, for a caller that mounts only the CA bundle and never presents
the pair as a client certificate.
*/}}
{{- define "sutura.nodeCertificate" -}}
- name: node
  csi:
    driver: csi.cert-manager.io
    readOnly: true
    volumeAttributes:
      csi.cert-manager.io/issuer-name: {{ .root.Values.workerPool.issuer.name }}
      csi.cert-manager.io/issuer-kind: {{ .root.Values.workerPool.issuer.kind }}
      csi.cert-manager.io/dns-names: {{ printf "%s.%s.svc" .name .root.Release.Namespace }}
      csi.cert-manager.io/key-usages: {{ .usages | default "digital signature,key encipherment,server auth,client auth" }}
      csi.cert-manager.io/duration: {{ .root.Values.workerPool.certificateDuration }}
      csi.cert-manager.io/fs-group: {{ include "sutura.nodeGroup" .root | quote }}
{{- end -}}

{{/*
The group a node certificate's files belong to. The driver writes them readable by that group alone,
so every pod mounting one runs in it as `fsGroup` - the image's own group is not relied on.
*/}}
{{- define "sutura.nodeGroup" -}}
{{- .Values.podSecurityContext.fsGroup | default .Values.podSecurityContext.runAsGroup | default 65532 -}}
{{- end -}}

{{/*
`podSecurityContext`, in the group `sutura.nodeGroup` names when the pod mounts a node certificate.
*/}}
{{- define "sutura.podSecurityContext" -}}
{{- $context := deepCopy .Values.podSecurityContext -}}
{{- if .Values.workerPool.enabled -}}
{{- $_ := set $context "fsGroup" (include "sutura.nodeGroup" . | int64) -}}
{{- end -}}
{{- toYaml $context -}}
{{- end -}}

{{/*
The pod template's annotations: the checksum of the ConfigMap the pod mounts, merged with
`podAnnotations`. A values-only change to `config.base` or `config.environment` rewrites the
ConfigMap but leaves the running pod on the old settings, because the pod reads the mount once at
start; the checksum changes the pod template, so the Deployment rolls. The operator's pod mounts no
ConfigMap and is not hashed. Secrets mounted from outside the chart cannot be hashed by the chart
and still need a restart.
*/}}
{{- define "sutura.configChecksum" -}}
{{- printf "%s" (include (print $.Template.BasePath "/configmap.yaml") . | sha256sum) -}}
{{- end -}}

{{- define "sutura.podAnnotations" -}}
{{- $annotations := dict "checksum/config" (include "sutura.configChecksum" .) -}}
{{- range $key, $value := .Values.podAnnotations -}}
{{- $_ := set $annotations $key $value -}}
{{- end -}}
{{- toYaml $annotations -}}
{{- end -}}

{{/*
The operator's tag: an explicit `workerPool.operator.image.tag`, else the app version with
`-operator`, then `-musl` when `image.variant` is `musl`.
*/}}
{{- define "sutura.operatorImageTag" -}}
{{- .Values.workerPool.operator.image.tag | default (printf "%s-operator%s" .Chart.AppVersion (ternary "-musl" "" (eq .Values.image.variant "musl"))) -}}
{{- end -}}

{{/*
The image tag: an explicit `image.tag` as it is, else the app version with `-performance` when
`image.performance` is set and `-musl` when `image.variant` is `musl`. Any other variant is refused,
so a misspelling cannot select the glibc image.
*/}}
{{- define "sutura.imageTag" -}}
{{- $suffix := dict "musl" "-musl" "glibc" "" -}}
{{- if not (hasKey $suffix (toString .Values.image.variant)) -}}
{{ fail (printf "image.variant is %q: it must be exactly musl or glibc" (toString .Values.image.variant)) }}
{{- end -}}
{{- .Values.image.tag | default (printf "%s%s%s" .Chart.AppVersion (ternary "-performance" "" .Values.image.performance) (get $suffix .Values.image.variant)) -}}
{{- end -}}

{{/*
`workerPool.addressFamily` as `server.nodes.address_family` spells it: `auto`, `ipv4` or `ipv6`, empty
when unset so the binary's own default (`auto`) applies. Any other spelling is refused, so a typo
fails the render rather than the pod's start.
*/}}
{{- define "sutura.addressFamily" -}}
{{- $family := toString (default "" .Values.workerPool.addressFamily) -}}
{{- if and $family (not (has $family (list "auto" "ipv4" "ipv6"))) -}}
{{ fail (printf "workerPool.addressFamily is %q: it must be exactly auto, ipv4 or ipv6" $family) }}
{{- end -}}
{{- $family -}}
{{- end -}}

{{/*
`image.digest` validated: exactly `sha256:` then 64 lower-case hex digits, the shape `docker pull
repo@digest` and `crane digest` both produce. Catches a copy-pasted tag or a truncated digest at
render time rather than at `kubectl apply` or, worse, a pull that silently falls back to `latest`.
*/}}
{{- define "sutura.requireDigestShape" -}}
{{- if not (regexMatch "^sha256:[0-9a-f]{64}$" .) -}}
{{ fail (printf "image.digest %q is not a digest: it must be exactly sha256: followed by 64 lower-case hex digits, as `docker inspect --format '{{.RepoDigests}}'` or the registry's own manifest API reports it" .) }}
{{- end -}}
{{- end -}}

{{/*
The app image: `image.repository@image.digest` when `image.digest` is set - pinning the exact
bytes a repushed tag could otherwise swap underneath a release (github.com/telekom/sutura#1680
finding 7) - else `image.repository:sutura.imageTag` as before. STATED LIMIT: nothing here verifies
the digest actually names an image for this chart's architecture or variant; an operator sets it
from a `docker pull` or a registry's own digest, not guessed.
*/}}
{{- define "sutura.image" -}}
{{- if .Values.image.digest -}}
{{- include "sutura.requireDigestShape" .Values.image.digest -}}
{{- printf "%s@%s" .Values.image.repository .Values.image.digest -}}
{{- else -}}
{{- printf "%s:%s" .Values.image.repository (include "sutura.imageTag" .) -}}
{{- end -}}
{{- end -}}

{{/*
The operator's image, pinned by `workerPool.operator.image.digest` the same way `sutura.image`
pins the app image.
*/}}
{{- define "sutura.operatorImage" -}}
{{- if .Values.workerPool.operator.image.digest -}}
{{- include "sutura.requireDigestShape" .Values.workerPool.operator.image.digest -}}
{{- printf "%s@%s" .Values.image.repository .Values.workerPool.operator.image.digest -}}
{{- else -}}
{{- printf "%s:%s" .Values.image.repository (include "sutura.operatorImageTag" .) -}}
{{- end -}}
{{- end -}}

{{/*
`runtime.engineWorkerThreads`, derived from `resources.limits.cpu` when the operator has not
set it explicitly - #149 branch 3. `available_parallelism` (`runtime.engine_worker_threads` in
docs/serving.md) reports the HOST's core count, which over-counts under a CPU quota; this closes that
trap the same way an operator would by hand, by rounding the limit up to a whole thread. An
explicit `runtime.engineWorkerThreads` always wins, and an absent limit leaves the key unset -
the binary's own "as many threads as this machine reports" default, unchanged from before this
template existed.

Accepts a bare core count ("2", "1.5") or a millicpu suffix ("1500m"); rounds UP so a
fractional limit never asks for zero threads, and clamps to `WorkerCount::MAX`
(`crates/sutura-config/src/runtime.rs`) so a limit typo cannot request a thousand threads. A
limit that parses to no cores at all fails the render rather than silently deriving one thread.
*/}}
{{- define "sutura.engineWorkerThreads" -}}
{{- if .Values.runtime.engineWorkerThreads -}}
{{- .Values.runtime.engineWorkerThreads -}}
{{- else if (dig "limits" "cpu" "" .Values.resources) -}}
{{- $cpu := dig "limits" "cpu" "" .Values.resources | toString -}}
{{- $cores := 0.0 -}}
{{- if hasSuffix "m" $cpu -}}
{{- $cores = divf (trimSuffix "m" $cpu | float64) 1000.0 -}}
{{- else -}}
{{- $cores = float64 $cpu -}}
{{- end -}}
{{- if le $cores 0.0 -}}
{{ fail (printf "resources.limits.cpu %q is not a quantity this chart can derive runtime.engineWorkerThreads from - set runtime.engineWorkerThreads explicitly" $cpu) }}
{{- end -}}
{{- min 256 (max 1 (ceil $cores | int)) -}}
{{- end -}}
{{- end -}}

{{/*
`runtime.workingSetMaxBytes`, derived from `resources.limits.memory` when the operator has not
set it explicitly - #149 branch 3, the second trap: `runtime.working_set_max_bytes` in
`docs/serving.md` ships at one provisional gibibyte, unrelated to whatever memory limit the
Deployment actually carries.
An explicit `runtime.workingSetMaxBytes` always wins; an absent limit leaves the key unset.

Reserves a fixed fraction of the limit rather than handing over all of it: `docs/serving.md`'s
`resources_exhausted` refusal (`422`) only comes back if the ceiling trips before the kernel OOM-kills
the container at the cgroup limit, and this process's own RSS (binary, thread stacks, page
cache) is never zero. 0.75 is a chosen headroom, not a measurement - the same status
`WorkingSetCeiling::DEFAULT_BYTES` itself carries - and the escape hatch for a deployment that
has measured its own overhead is the same one above: set `runtime.workingSetMaxBytes` directly.

Accepts the binary (Ki/Mi/Gi/Ti) and decimal (K/M/G/T) suffixes Kubernetes quantities use, or a
bare byte count; an exponential quantity ("1e3") is not supported and is read as a bare number,
which is this template's stated limit rather than a silent one. A quantity that parses to
nothing (`Pi`, a lowercase `k`, a typo) fails the render rather than deriving a zero ceiling.
*/}}
{{- define "sutura.workingSetMaxBytes" -}}
{{- if .Values.runtime.workingSetMaxBytes -}}
{{- .Values.runtime.workingSetMaxBytes -}}
{{- else if (dig "limits" "memory" "" .Values.resources) -}}
{{- $mem := dig "limits" "memory" "" .Values.resources | toString -}}
{{- $bytes := 0.0 -}}
{{- if hasSuffix "Ki" $mem -}}
{{- $bytes = mulf (trimSuffix "Ki" $mem | float64) 1024.0 -}}
{{- else if hasSuffix "Mi" $mem -}}
{{- $bytes = mulf (trimSuffix "Mi" $mem | float64) 1048576.0 -}}
{{- else if hasSuffix "Gi" $mem -}}
{{- $bytes = mulf (trimSuffix "Gi" $mem | float64) 1073741824.0 -}}
{{- else if hasSuffix "Ti" $mem -}}
{{- $bytes = mulf (trimSuffix "Ti" $mem | float64) 1099511627776.0 -}}
{{- else if hasSuffix "K" $mem -}}
{{- $bytes = mulf (trimSuffix "K" $mem | float64) 1000.0 -}}
{{- else if hasSuffix "M" $mem -}}
{{- $bytes = mulf (trimSuffix "M" $mem | float64) 1000000.0 -}}
{{- else if hasSuffix "G" $mem -}}
{{- $bytes = mulf (trimSuffix "G" $mem | float64) 1000000000.0 -}}
{{- else if hasSuffix "T" $mem -}}
{{- $bytes = mulf (trimSuffix "T" $mem | float64) 1000000000000.0 -}}
{{- else -}}
{{- $bytes = float64 $mem -}}
{{- end -}}
{{- if le $bytes 0.0 -}}
{{ fail (printf "resources.limits.memory %q is not a quantity this chart can derive runtime.workingSetMaxBytes from - set runtime.workingSetMaxBytes explicitly" $mem) }}
{{- end -}}
{{- floor (mulf $bytes 0.75) | int64 -}}
{{- end -}}
{{- end -}}
