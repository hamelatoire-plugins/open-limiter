---
status: accepted (built)
---

# The Windows installer is built with Inno Setup

Copying bundles into `C:\Program Files\Common Files` by hand puts off users who don't know where plugins live. CI builds an installer with [Inno Setup](https://jrsoftware.org/isinfo.php) from `installer/windows/limiter.iss`, with a checkbox for each format. It's the family's script with its own `AppId`.

## Considered Options

- **WiX (MSI):** the Windows-native format, but far more ceremony for two files.
- **Zips only:** the zips are still attached to each release for people who prefer them.

## Consequences

- Never change the `AppId` in `limiter.iss`: Windows uses it to find the installed copy to upgrade or uninstall.
- The installer isn't signed, so SmartScreen warns about it until the project has a code-signing certificate.
