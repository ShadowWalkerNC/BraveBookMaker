fn main() {
    match pagemaster_lib::run_library_cli(std::env::args_os().skip(1)) {
        Ok(receipt) => println!("{receipt}"),
        Err(error) => {
            eprintln!("{}", serde_json::json!({"error":error,"published":false}));
            std::process::exit(2);
        }
    }
}