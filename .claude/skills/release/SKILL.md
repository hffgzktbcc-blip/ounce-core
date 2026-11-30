---
name: release
description: Use when you prepare a version bump or release-candidate dry run for ounce-core; never to tag or publish.
---

# Release preparation

Rules: [CONTRIBUTING.md](../../../CONTRIBUTING.md) "Versioning and releases". Workflow: `.github/workflows/release.yml`.

## Owner-gated: agents never do these

Git tags, GitHub releases, GitHub Marketplace listing, crates.io publishing and GHCR image visibility. Prepare the PR and stop. The owner tags.

## What a version bump touches

1. `Cargo.toml` `version`, then `Cargo.lock` (a plain `cargo build` rewrites it).
2. `CITATION.cff` `version`.
3. `CHANGELOG.md`: rename `## Unreleased` to `## X.Y.Z — YYYY-MM-DD (released)` and open a new empty `## Unreleased` above it.
4. `docs/releases/vX.Y.Z.md`, in the style of [v0.12.0.md](../../../docs/releases/v0.12.0.md): absolute `https://github.com/hffgzktbcc-blip/ounce-core/blob/vX.Y.Z/...` links (GitHub publishes the file as the release page), each headline number linked to its evidence and its reference.
5. `python3 scripts/refresh_notice_review.py` because the `Cargo.toml` and `Cargo.lock` hashes in `docs/RELEASE_NOTICE_REVIEW.json` change. A 29 Nov dry run failed at packaging with "Notice review identity is stale for Cargo.lock" until this was run. Check the lock diff and `cargo deny check` first; a new dependency needs a licence look.

Then run `python3 scripts/check_pins.py` (Cargo.toml, CITATION.cff, CHANGELOG and the notes file must agree) and `python3 scripts/refresh_notice_review.py --check`.

## Release notes wording

The `publish` job refuses notes that match: a `# ` title containing "draft" or "not published"; a `**Status:` line containing "draft", "release prep", "not yet tagged" or "not yet published"; a `## Before tagging` heading; the text "tag pending owner decision". Write final-tense notes.

## Dry run

Dispatch `release.yml` on your branch (REST: `gh api -X POST repos/hffgzktbcc-blip/ounce-core/actions/workflows/release.yml/dispatches -f ref=<branch>`). It builds, tests and uploads qualification artifacts only. The `publish` job runs only on a `v*` tag push. `publish-ghcr` runs on a tag push (publishes `:$version` and `:latest`), or on a `main` dispatch when the `publish_ghcr` input is set (publishes `:latest` and a sha tag, not `:$version`, from reviewed and attested Linux archives). A dispatch from any other branch cannot overwrite `:latest`.

Also dispatch `ci.yml` and `differential.yml` on the release branch for the full matrix (CONTRIBUTING.md lists the conditions for shipping).
