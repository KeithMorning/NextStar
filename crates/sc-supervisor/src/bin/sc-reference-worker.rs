use std::{env, fs};
fn main() {
    let args: Vec<_> = env::args_os().collect();
    if args.len() != 4 {
        std::process::exit(2)
    }
    let key = args[3]
        .to_string_lossy()
        .parse::<u8>()
        .unwrap_or_else(|_| std::process::exit(3));
    let mut bytes = fs::read(&args[1]).unwrap_or_else(|_| std::process::exit(4));
    for byte in &mut bytes {
        *byte ^= key;
    }
    fs::write(&args[2], bytes).unwrap_or_else(|_| std::process::exit(5));
}
