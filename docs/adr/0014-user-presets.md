---
status: accepted (built)
---

# User presets are JSON files in a per-user folder, handled by a module every plugin copies

Users can save the current settings as a preset of their own, load it later from the same menu as the factory presets ([ADR 0012](0012-factory-presets.md)), and delete it. All of it is in `src/user_presets.rs`, which has nothing specific to Open Limiter: the plugin passes in its name, its CLAP ID, the parameters a preset leaves alone (`presets::KEPT`) and its factory presets. Every Hamelatoire plugin copies that file unchanged, since the plugins share no crate. The design is the one [Open Lo-fi's ADR 0016](https://github.com/hamelatoire-plugins/open-lofi/blob/main/docs/adr/0016-user-presets.md) records; this ADR only notes what differs here.

## Where the files go

One file per preset, `<name>.json`, in:

| System  | Folder                                                    |
| ------- | --------------------------------------------------------- |
| Windows | `Documents\Hamelatoire\Open Limiter\Presets`              |
| Linux   | `~/Documents/Hamelatoire/Open Limiter/Presets` (the XDG documents folder, else `~/.local/share`) |
| macOS   | `~/Library/Audio/Presets/Hamelatoire/Open Limiter/Presets` |

The editor's Folder button opens the folder in the file manager.

## The file

```json
{
  "format": 1,
  "plugin": "com.hamelatoire.limiter",
  "name": "My Master",
  "values": { "gain": 4.0, "ceiling": -1.0, "lookahead": 3.0, "release": 100.0, "auto-release": 1.0, "link": 1.0, "true-peak": 1.0 }
}
```

- `values` has every parameter, by its `#[id]`, as a **plain** value: dB and ms as shown, switches as 0 or 1, stereo link from 0 to 1.
- The file name is the preset's name in the menu, so renaming a file renames the preset.
- `plugin` is the CLAP ID, so a file dropped in another plugin's folder is skipped.

## Compatibility

- Unknown IDs are ignored, and missing IDs go back to their default, so loading a preset always gives the same sound.
- A file that isn't valid JSON, has a value of the wrong type, has a newer `format` or another plugin's ID is skipped; the menu counts the skipped files.

## Behaviour

- Loading goes through the host (`GuiContext`), one gesture per parameter, so it's undoable and automatable. The `KEPT` list is empty here, as it is for the factory presets: every control is part of a limiter's sound, so a user preset sets all of them.
- The menu shows the selected user preset's name while every parameter matches it, then the factory preset that matches, then "Custom".
- The selected user preset's name is a `#[persist]` field (`user-preset`), so it survives closing the editor and reloading the project. It's only written from the GUI thread and by the host's state loading, never read by `process`.
- Save asks for a name and asks before replacing an existing file. The file is written to a temporary file and renamed, so a failed write never leaves half a preset. Delete asks first and removes the file.
- All file access is on the GUI thread. The audio thread never touches it.

## Considered Options

- **The host's own preset system:** it differs per host and format and doesn't move between hosts (ADR 0012).
- **Normalized values:** a range change would silently turn every saved preset into a different sound.
- **One file with every preset:** harder to share one preset, and one bad write loses them all.
- **A shared crate:** the plugins are separate repositories with no shared crate; a copied file with its tests keeps each repository building on its own.

## Consequences

- Changing `Plugin::NAME` moves the presets folder; don't, or move the files.
- A fix to `src/user_presets.rs` has to be copied to every plugin.
- `user-preset` is a saved identity like the parameter IDs: renaming it loses the name the menu remembers in existing projects.
- The module's own tests (save and load round trip, unknown and missing IDs, bad files, names, folders) run with `cargo test --lib`. How a preset sounds is still a matter for listening.
