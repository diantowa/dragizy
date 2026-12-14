//! Says whether each file would work here, without installing it:
//! `cargo run --example check -- *.deb *.rpm *.AppImage`
use dragizy::{Dirs, Package, system::System};
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let dirs = Dirs::for_user()?;
    let system = System::detect();
    for file in std::env::args_os().skip(1) {
        let start = Instant::now();
        let package = match Package::open(file.as_ref(), &dirs) {
            Ok(package) => package,
            Err(error) => {
                println!("{}: refused: {error}", file.display());
                continue;
            }
        };
        println!(
            "{}: {} {} as {}, in {:.1?}",
            file.display(),
            package.title,
            package.version,
            package.name,
            start.elapsed()
        );
        println!("  icon: {:?}", package.icon);
        if !package.commands().is_empty() {
            println!("  commands: {}", package.commands().join(" "));
        }
        if let Some(old) = &package.installed {
            println!("  replaces: {old}");
        }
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
