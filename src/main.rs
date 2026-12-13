//! compiled 泳道入口：stdin 读一个 JSON 请求，stdout 写一个 JSON 结果。

use std::io::Read;

use bs_ftshare_engine::{ABI, API_VERSION, COMPAT, PLUGIN_ID, VERSION};

#[tokio::main]
async fn main() {
    if std::env::args().skip(1).any(|arg| arg == "--version" || arg == "-V") {
        println!("{PLUGIN_ID} {VERSION} (abi={ABI} api={API_VERSION} compat={COMPAT})");
        return;
    }
    let mut input = String::new();
    if let Err(e) = std::io::stdin().read_to_string(&mut input) {
        eprintln!("读取 stdin 失败：{e}");
        std::process::exit(2);
    }
    let (out, code) = bs_ftshare_engine::handle(&input).await;
    println!("{out}");
    std::process::exit(code);
}
