---
name: update-website
description: Bring the GitHub Pages site in site/ up to date with the latest release of Open Limiter, and open a pull request with the changes. Use after every release, or when the user asks to update, refresh or check the website, or says the site is out of date.
---

# Update the website for a release

The site in `site/` describes the plugin and links to the downloads of the latest GitHub release. `site/download.js` already finds the latest release's files when the page loads, so links to files the release has keep working without changes. What goes stale is everything written by hand: the formats, platforms and features, the install steps, the download cards and the screenshot. This skill brings those up to date with what the release actually contains.

## 1. See what the release contains

```sh
gh release list -R hamelatoire-plugins/open-limiter -L 2
gh release view <tag> -R hamelatoire-plugins/open-limiter --json tagName,body,assets
```

Without a tag from the user, use the newest release. Then list what changed since the release before it:

```sh
git fetch --tags origin
git log --oneline <previous-tag>..<tag>
git diff --stat <previous-tag>..<tag>
```

Also check that release's notes. Look in particular for:

- new or removed formats (VST3, CLAP, Audio Unit) or platforms, in `.github/workflows/build.yml`, `bundler.toml` and `au/`
- a new or renamed release file, from the `assets` list
- new features or settings, in `README.md`'s feature list and `src/`
- new views, channels or settings, in the parameters in `src/lib.rs`
- changed install folders or steps, in `README.md` and `installer/`
- a new screenshot in `docs/screenshots/` that the README now uses

If nothing a visitor would see changed (only fixes, CI or docs), say so and stop. Open no pull request.

## 2. Check the site against it

Read `site/index.html` in full and compare each part with what the release contains:

- **The header, the meta and og descriptions, and the tag list near the top:** formats and platforms.
- **"What it does":** features, views and the ranges of the settings (gain, ceiling, lookahead, release, link).
- **"Formats":** one card per format, with the hosts that need it.
- **"Download":** one link per release file. Use `data-asset="<exact file name>"` for names without a version. Use `data-asset-pattern="<regex>"` with `data-fallback` for names that include the version, such as the Windows installer. Each link's `<span>` says what's in the file.
- **"Installing the plugins":** the install folder for each format and system, and the quarantine step for macOS bundles.
- **The screenshot:** `.github/workflows/pages.yml` copies it in from `docs/screenshots/`. Change which file the page uses only if the README changed its own screenshot.

Every file name must match a real asset of the release exactly. Never link a file the release doesn't have. Every claim must hold for that release, not for unreleased work on `main`.

## 3. Edit and check it

- Edit only the files in `site/`. Keep the plain HTML and CSS, with no build step, and match the page's existing style and wording.
- Open `site/index.html` in a browser, in the built-in browser pane if you have one, at desktop and mobile widths. Check every changed link, and confirm that download.js keeps or hides each one correctly for the current release.
- Take screenshots of the changed sections.

## 4. Open the pull request

- Branch from `main`, for example `website-<tag>`. Stage the files in `site/` by exact path, and commit with the GitHub noreply address.
- Open the pull request with the title "Update the website for <tag>". In its description, list each change and the release fact it comes from, and add the screenshots.
- Don't add a `release:` label: the site isn't part of a release. A pull request that only changes `site/` skips the plugin builds, so its required checks pass quickly.
- When it merges, `.github/workflows/pages.yml` deploys the site.
