# LuminalShine Implementation Plan

> **For implementers:** Use checkbox steps to track progress.

**Goal:** Add browser streaming and private Moonlight access alongside the existing Windows management backend.

**Architecture:** Start with a separate portable LuminalShine process. Add dedicated passkey-gated HTTPS signaling and validate private UDP media independently.

**Tech Stack:** LuminalShine, Windows 11, NVENC, Moonlight, Cloudflare Access and MeshCentral.

**Spec:** [LuminalShine runbook](../../luminalshine.md)

## Global Constraints

Keep MeshCentral available throughout. Preserve its existing tunnel and authentication. Use free components, no public native ports, no driver or restart during the remote-only phase, and no frontend work.

## Review Focus

Check the package signer and dependencies, startup display recovery, TCP and UDP bindings, separate edge and native authorization, and the difference between requested and delivered frame rates.

## Tasks

- [x] Inventory the host and record MeshCentral's baseline.
- [x] Verify the upstream release, review published advisories, and extract the portable build without running it.
- [x] Document the local profile, external route design, and rollback.
- [x] Confirm independent recovery availability and trial the portable process on loopback. The host had no prior LuminalShine installation or configuration to back up.
- [ ] Verify authenticated local browser and Moonlight streaming, NVENC, input, audio, and performance.
- [ ] Prepare and approve independent Cloudflare routes and private media policies. Test denial, encrypted transport, authenticated off-site playback and MeshCentral continuity.
