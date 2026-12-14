//! Installs a .deb without a window: `cargo run --example install -- file.deb`
use dragizy::{Dirs, Package};
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let deb = std::env::args_os().nth(1).expect("give a .deb file");
    let dirs = Dirs::for_user()?;
    let start = Instant::now();
    let package = Package::open(deb.as_ref(), &dirs)?;
    println!(
        "{} {} (now: {:?}) icon {:?}",
        package.title, package.version, package.installed, package.icon
    );
    println!("checked in {:?}", start.elapsed());
    let start = Instant::now();
    println!("{:?} in {:?}", package.install()?, start.elapsed());
    Ok(())
}
