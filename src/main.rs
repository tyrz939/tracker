fn main() -> eframe::Result {
    // With words after it, it is a command (`render`, `list`, `check`, `alias`); bare, the tracker.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        if let Err(e) = tracker::render::main(args) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    tracker::ui::run()
}
