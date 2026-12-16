//! Runs the demo node on this computer behind a pseudo-terminal and prints its port, for example
//! `hyphos --port /dev/pts/3 call {{identifier}}.echo '{"value": 41}'`. Linux and macOS only (WSL on Windows).

#[cfg(unix)]
fn main() -> std::io::Result<()> {
    use {{crate}}_nodes::Demo;
    use hyphos_core::simulator::Simulator;

    let simulator = Simulator::new(Demo::new()).open()?;
    println!("{}", simulator.port());
    simulator.run()
}

#[cfg(not(unix))]
fn main() -> std::process::ExitCode {
    eprintln!("the simulator needs a pseudo-terminal: Linux or macOS only (use WSL on Windows)");
    std::process::ExitCode::FAILURE
}
