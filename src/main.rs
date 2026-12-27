fn main() {
    if let Err(error) = mac_peripheral_studio::run() {
        eprintln!("Tactpair: {error:#}");
        std::process::exit(1);
    }
}
