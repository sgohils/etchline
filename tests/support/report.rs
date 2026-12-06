use serde_json::Value;

pub fn read(reply: Value) -> Value {
    match reply["report"].as_str() {
        Some(path) => serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap(),
        None => reply,
    }
}
