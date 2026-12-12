//! Manifest, icon and version resource: see `crates/build`.

fn main() {
    winvski_build::embed(winvski_build::Elevation::AdminInRelease);
}
