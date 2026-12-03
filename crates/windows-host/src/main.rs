fn main() {
    if let Err(error) = estab_host::run_cli() {
        eprintln!("EsTab: {error}");
        std::process::exit(1);
    }
}
