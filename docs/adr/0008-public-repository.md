---
status: accepted (built)
---

# The repository is public so that main can be protected

GitHub's free plan doesn't apply rulesets or branch protection to private repositories. As with the other plugins, the repository is public so that a ruleset on `main` can require a pull request, block force pushes and deletion, and require the `Build windows`, `Build linux` and `Build macos-universal` checks. Being public also suits the GPL licence ([ADR 0002](0002-gpl-licence.md)).

## Consequences

- Renaming the build job in `.github/workflows/build.yml` means updating the ruleset, which requires those check names.
- Commits must not carry a personal email address. Use the GitHub noreply address.
