---
status: accepted (built)
---

# A release label on the pull request publishes a release

Whoever merges a pull request decides whether it ships. CI publishes a GitHub release when the merged pull request carries `release:patch`, `release:minor` or `release:major`, with each platform's plugins zipped and attached and the Windows installer beside them. The label decides which part of the newest `v*` tag goes up. The first release is `v0.1.0` whatever the label. Pushing a tag such as `v0.2.0` releases that version as is. CI stamps the version into `Cargo.toml` before building, so the plugins report the same version as their release.

## Considered Options

- **A release for every merge:** simple, but documentation and CI changes would each publish a release that changes nothing for users.
- **Conventional-commit messages read by a tool such as release-please:** it needs a release pull request and a commit-message format these repositories don't otherwise use.

## Consequences

- A merge without a release label publishes nothing. Add the label before merging, because CI reads it when the merge lands on `main`.
- Pushes to `main` run one at a time, so two releases can't take the same version.
