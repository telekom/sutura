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

The shared type does not itself prevent a transport from bypassing the renderer. The MCP SDK may
also fail to serialize structured content; that error is logged and a text failure remains. Coverage
of both transports and a gate against bypasses are required before this contract is accepted.
