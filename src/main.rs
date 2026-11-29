use limiter::OpenLimiter;
use nice_plug::prelude::*;

fn main() {
    nice_export_standalone::<OpenLimiter>();
}
