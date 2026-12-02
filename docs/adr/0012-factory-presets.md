---
status: accepted (built)
---

# Factory presets

A PRESET menu in the header offers starting points: Safety Peak Catch, Streaming Master, Loud Master, Drum Bus Smash, Vocal Peak Control, Bass Leveler and Wide Mix Bus. They live in `src/presets.rs` as lists of parameter values by ID, in plain units (switches 0 or 1). Open Limiter has one view, so the header is visible all the time.

- **A preset sets every parameter except the kept ones.** Any parameter a preset doesn't list goes back to its default, so a preset always lands on the same sound whatever was set before. `KEPT` is empty: the family's other plugins keep their global controls (mix, output, oversampling), but every control here shapes the result. The ceiling is the delivery target a preset is about (-1 dBTP for streaming, -0.3 for a safety catch), the gain is how hard it limits, and the lookahead and true-peak mode set the latency, which a drum bus can do without and a master can't.
- **Presets go through the host.** Applying one sets each parameter with a begin/set/end gesture through the `GuiContext`, like a knob move, so the host can undo it and records it as automation. Lookahead and True peak aren't automatable, but still go through the host so undo works and the plugin reports the new latency.
- **The menu shows "Custom" once a knob moves.** It shows the name of the preset every parameter still matches, or "Custom" when none does. Hovering a preset shows what it's for.

## Considered Options

- **Host presets only (CLAP/VST3 preset files):** each host shows them differently and some not at all; the menu is the same everywhere. Hosts can still save their own presets as usual.
- **Leave unlisted parameters alone:** a preset would sound different depending on what was set before, and the menu couldn't tell whether it still applies.
- **Set the parameters directly instead of through the host:** the host wouldn't know they changed, so undo, automation and the host's display would be out of step.
- **Keep Gain and Ceiling, like the family's output controls:** a limiter preset is mostly those two, so presets would differ only in their timing.

## Consequences

- A new parameter goes back to its default whenever a preset is applied. Give it a value in the presets that need one, or add it to `KEPT`.
- Picking a preset can change the latency, which the host picks up as with a knob move.
- `nan_free_through_every_preset` (which also checks the ceiling holds), `presets_name_real_parameters_in_range` and `an_applied_preset_is_recognised_until_a_knob_moves` cover the presets; how they sound still needs listening to on real material.
- The factory menu isn't saved: it's worked out from the parameters, so a session reopens on the preset it still matches. The menu also lists the user presets ([ADR 0014](0014-user-presets.md)), and the name of the last user preset is saved with the project.
