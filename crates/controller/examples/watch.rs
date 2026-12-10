//! Print controller events and recognized bindings, to check a pad and its
//! mapping: `cargo run -p veyveytool-controller --features listen --example watch -- "R1+R2" "R1, R1"`.
fn main() {
    let bindings: Vec<(String, veyveytool_controller::Gesture)> = std::env::args()
        .skip(1)
        .map(|text| {
            let gesture = text.parse().unwrap_or_else(|e| panic!("{text}: {e}"));
            (text, gesture)
        })
        .collect();
    let (send, signals) = std::sync::mpsc::channel();
    let _listener =
        veyveytool_controller::listen(bindings, veyveytool_controller::Timing::default(), send)
            .expect("valid bindings");
    eprintln!("Listening; press buttons (Ctrl+C stops)");
    for signal in signals {
        println!("{signal:?}");
    }
}
