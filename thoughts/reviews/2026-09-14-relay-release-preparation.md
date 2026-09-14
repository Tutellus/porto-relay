# Relay release preparation — post-review

Date: 2026-09-14. Verdict: **ready with noted follow-up** for a pull request,
not a deployment approval.

## Scope and base

Repository: `Tutellus/porto-relay`. Working branch:
`codex/n02-idempotent-submission`. Implementation base / merge base:
`6757a25246ae1d322b4a95bdcf23e41836b699a2`.
Remote `main`, refreshed before publication:
`bbbaf3f7ac50a3cf886cf9544733b317f03fdca9`.
The intervening upstream commit changes four tool endpoint references, outside
this patch. No unrelated upstream changes are reverted by the PR diff.

Includes durable N02 admission, migration 32 and SQLx offline metadata, TLS feature
and tests, and the Tutellus image pipeline. HumanWallet frontend N03 and Swarm
configuration belong to other repositories and are not included here.

## Review result

No blocking defect identified in the reviewed change set. Reviewed request identity,
replay before revalidation, concurrent admission, atomic persistence, storage
backend parity, legacy bundles, post-commit notification, and migration behavior.
The request fingerprint covers the complete typed signed request and uses sorted
JSON object keys. Single-chain and interop admission persist identity, associations
and durable work together; only the winner notifies the service.

TLS uses SQLx's existing connection options with Rustls. The tests require
`verify-full`, verify specific negative causes rather than generic connection
failure, and isolate the destructive connection test from the remote read-only
probe. The pipeline gates image publication on storage/TLS tests, keeps PR builds
unpublished and unauthenticated to the registry, and names the Buildx builder
explicitly. Real runtime credentials and generated certificate keys are not
included in this change set.

## Requirement mapping and evidence

| Requirement | Evidence | Result |
| --- | --- | --- |
| N02-A: identical signed request preserves bundle/status/receipts | Confirmed replay E2E and prior N02 local campaign; committed regression test | PASS in prior N02 validation |
| N02-B: atomic concurrent admission and recovery | Memory/Postgres admission contracts, 32 concurrent candidates, forced rollback and reopened pool | PASS; repeated over TLS |
| N02-C: changed content and legacy bundles cannot silently create work | Conflict/legacy assertions and upgrade test | PASS |
| N02-D: multi-leg association and additive migration | Storage interop Init/Done assertions and schema 31→32 test | PASS; migration repeated over TLS |
| TLS: verified transport, invalid certificate/host rejection and reconnect | Six `postgres_tls` tests using disposable PostgreSQL 17.6 | PASS |
| Supabase compatibility of SQLx connection | Exact read-only TLS test against staging session pooler: three connections and prepared SELECTs | PASS; no remote migration |
| Tutellus publication conventions | Actionlint 1.7.12, Bash/YAML validation and ten tag/ref scenarios | PASS locally; first GitHub run pending |

Latest local TLS run: six TLS tests and three N02 storage tests passed. Full relay
binary compiled with `cargo build --locked --offline --bin relay` on Linux ARM64
(dev profile), and `--help` ran without network. Nightly format check passed.
The earlier N02 evidence includes 71 library tests passing, three ignored and
three external tests filtered, and the confirmed-replay E2E. These earlier checks
are not represented as a new full-suite run after TLS.

## Rollout constraints and follow-up

- Stop old emitters before migration. Old binaries neither honor admission
  identities nor accept migration 32. Rollback requires a compatible pre-upgrade
  backup and reconciliation; do not delete identities or run old/new emitters together.
- N02 deduplicates the same signed request. A new quote/nonce for the same user
  intention is the separately scoped N03 application concern.
- Persisted unnotified work is recovered through existing restart behavior;
  no new live supervisor or guarantee of a crash at the exact COMMIT instruction
  is claimed. No new LayerZero end-to-end campaign was run.
- Prior strict clippy failures were reproduced on the baseline; no blanket
  suppression is introduced. A green full clippy gate is not claimed.
- This PR does not publish or deploy an image. Build/acceptance of the AMD64
  image, complete Supabase migration, runner/registry access and the `develop`
  release branch remain operational follow-up.
- Dockerfile bases/toolchains remain mutable. Deploy by the image digest; byte-for-byte
  reproducibility from a later rebuild is not yet guaranteed.

See [PostgreSQL TLS](../../docs/POSTGRES_TLS.md) and
[Tutellus pipeline](../../docs/TUTELLUS_PIPELINE.md) for reproducible commands.
