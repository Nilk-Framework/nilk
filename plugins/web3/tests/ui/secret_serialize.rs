use nilk_web3::Secret;

fn main() {
    let key = Secret::new(vec![1u8, 2, 3]);
    let _ = serde_json::to_string(&key);
}
