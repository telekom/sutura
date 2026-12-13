---
title: Typed agent failures
description: Share failure codes and retry guidance between agent transports while retaining protocol-specific framing.
---

# Typed agent failures

Status: **proposed**.

Agents need to distinguish a request shed before execution from one whose answer timed out while it
may still run. The application classifies failures without carrying internal causes into the
response. HTTP retains its status and problem body; MCP retains its text and error flag and adds
structured failure data. Both use the same code and retry guidance. A timeout advises narrowing the
request rather than immediately repeating work that may still hold a slot. Capacity advises trying
later; no retry duration is invented.

Expected domain refusals remain values with their existing wire tags. Malformed requests stay on
the protocol's request-error channel. Partial catalog results name provider failures with a closed
reason whose configuration setting exists only for a configuration refusal.

The shared type does not itself prevent a transport from bypassing the renderer. Clippy forbids the
MCP SDK's direct `error` and `structured_error` constructors outside the typed renderer. The pinned
SDK marks `CallToolResult` non-exhaustive, blocking external struct literals and struct update syntax;
assignment to its public `is_error` field and deserialization remain covered by review, not this gate.
Sutura's `serde_json` conversion can fail; that error is logged and a text failure remains.

The transport regressions and gate are implemented in this change. Their verification is limited to
the hosted results for the reviewed tree; acceptance of this decision remains pending.
