//! The factory presets (ADR 0012).
//!
//! A preset is a list of parameter values by ID, in plain units (switches 0 or 1). Any parameter
//! a preset leaves out goes back to its default, so applying a preset always lands on the same
//! sound. The editor applies them through the host like any other knob move, so they're
//! undoable and automatable, and it shows a preset's name for as long as every parameter still
//! matches it.

use nice_plug::context::gui::GuiContext;
use nice_plug::prelude::*;

pub struct Preset {
    pub name: &'static str,
    pub description: &'static str,
    pub values: &'static [(&'static str, f32)],
}

pub const PRESETS: [Preset; 7] = [
    Preset {
        name: "Safety Peak Catch",
        description: "Leaves the level alone and only catches the odd stray peak just under 0 dBTP",
        values: &[
            ("gain", 0.0),
            ("ceiling", -0.3),
            ("lookahead", 1.5),
            ("release", 50.0),
            ("auto-release", 0.0),
            ("link", 1.0),
            ("true-peak", 1.0),
        ],
    },
    Preset {
        name: "Streaming Master",
        description: "A few dB louder with a -1 dBTP ceiling, which leaves room for lossy encoding",
        values: &[
            ("gain", 3.0),
            ("ceiling", -1.0),
            ("lookahead", 5.0),
            ("auto-release", 1.0),
            ("link", 1.0),
            ("true-peak", 1.0),
        ],
    },
    Preset {
        name: "Loud Master",
        description: "Pushes a finished mix hard into a -0.5 dBTP ceiling, with auto release to \
                      keep it from pumping",
        values: &[
            ("gain", 7.0),
            ("ceiling", -0.5),
            ("lookahead", 2.5),
            ("auto-release", 1.0),
            ("link", 1.0),
            ("true-peak", 1.0),
        ],
    },
    Preset {
        name: "Drum Bus Smash",
        description:
            "Short lookahead and a fast release that flatten the hits and bring up the room",
        values: &[
            ("gain", 10.0),
            ("ceiling", -3.0),
            ("lookahead", 1.0),
            ("release", 30.0),
            ("auto-release", 0.0),
            ("link", 1.0),
            ("true-peak", 0.0),
        ],
    },
    Preset {
        name: "Vocal Peak Control",
        description:
            "Holds the loudest syllables down a few dB so the vocal sits steadily in the mix",
        values: &[
            ("gain", 4.0),
            ("ceiling", -6.0),
            ("lookahead", 3.0),
            ("release", 80.0),
            ("auto-release", 0.0),
            ("link", 1.0),
            ("true-peak", 0.0),
        ],
    },
    Preset {
        name: "Bass Leveler",
        description: "The longest lookahead and a slow release, so low notes are evened out \
                      without distorting",
        values: &[
            ("gain", 6.0),
            ("ceiling", -4.0),
            ("lookahead", 10.0),
            ("release", 250.0),
            ("auto-release", 0.0),
            ("link", 1.0),
            ("true-peak", 0.0),
        ],
    },
    Preset {
        name: "Wide Mix Bus",
        description: "Half-linked channels, so a loud hit on one side doesn't duck the other",
        values: &[
            ("gain", 4.0),
            ("ceiling", -1.0),
            ("lookahead", 4.0),
            ("release", 150.0),
            ("auto-release", 0.0),
            ("link", 0.5),
            ("true-peak", 1.0),
        ],
    },
];

/// The parameters a preset doesn't set itself. None: every control is part of a limiter
/// preset's sound, the ceiling and the gain included.
pub const KEPT: [&str; 0] = [];

impl Preset {
    /// The normalized value this preset gives the parameter, or `None` for one it keeps.
    ///
    /// # Safety
    ///
    /// `param` must point into parameters that are still alive.
    pub unsafe fn target(&self, id: &str, param: ParamPtr) -> Option<f32> {
        if KEPT.contains(&id) {
            return None;
        }
        unsafe {
            Some(match self.values.iter().find(|(i, _)| *i == id) {
                Some(&(_, plain)) => param.preview_normalized(plain),
                None => param.default_normalized_value(),
            })
        }
    }

    /// Whether every parameter matches this preset.
    pub fn matches(&self, params: &dyn Params) -> bool {
        params.param_map().into_iter().all(|(id, ptr, _)| unsafe {
            self.target(&id, ptr)
                .is_none_or(|t| (ptr.unmodulated_normalized_value() - t).abs() < 1e-4)
        })
    }

    /// Sets every parameter through the host, as one gesture per parameter.
    pub fn apply(&self, params: &dyn Params, gui: &GuiContext) {
        for (id, ptr, _) in params.param_map() {
            unsafe {
                if let Some(t) = self.target(&id, ptr) {
                    gui.raw_begin_set_parameter(ptr);
                    gui.raw_set_parameter_normalized(ptr, t);
                    gui.raw_end_set_parameter(ptr);
                }
            }
        }
    }
}

/// The preset the parameters match, if any.
pub fn current(params: &dyn Params) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.matches(params))
}
