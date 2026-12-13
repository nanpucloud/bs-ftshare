//! compiled 泳道入口：stdin 读一个 JSON 请求，stdout 写一个 JSON 结果。

use std::io::Read;

#[tokio::main]
async fn main() {
    let mut input = String::new();
    if let Err(e) = std::io::stdin().read_to_string(&mut input) {
        eprintln!("读取 stdin 失败：{e}");
        std::process::exit(2);
    }
    let (out, code) = bs_ftshare_engine::handle(&input).await;
    println!("{out}");
    std::process::exit(code);
}
