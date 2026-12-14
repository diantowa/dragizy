//! Says whether each .deb would work here, without installing it:
//! `cargo run --example check -- *.deb`
use dragizy::{Dirs, Package, system::System};

fn main() -> anyhow::Result<()> {
    let dirs = Dirs::for_user()?;
    let system = System::detect();
    for deb in std::env::args_os().skip(1) {
        let package = match Package::open(deb.as_ref(), &dirs) {
            Ok(package) => package,
            Err(error) => {
                println!("{}: refused: {error}", deb.display());
                continue;
            }
        };
        println!("{}: {} {}", deb.display(), package.title, package.version);
        if let Some(problem) = &package.problem {
            println!("  problem: {}", problem.text);
            let can_add = system.as_ref().is_some_and(|s| s.has_parts(&problem.parts));
            println!("  the system has them: {can_add}");
        }
        if let Some(native) = system.as_ref().and_then(|s| s.app(&package.name)) {
            println!("  native: {native:?}");
        }
    }
    Ok(())
}
