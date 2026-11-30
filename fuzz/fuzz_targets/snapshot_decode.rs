//! 目标：快照帧的字节级解码器对任意字节只答 `Ok`/`Err`。
//!
//! 这是最外面的一层——快照来自磁盘与网络，`decode` 里的一次 panic 就是宿主进程被内核
//! 杀掉（macOS 上是 `exit 137`，连错误文本都没有）。
//!
//! 这里只断言「不 panic」与「纯函数」两件事。不顺手断言 `hash_of(bytes) ==
//! fnv1a64(&bytes[..len-8])`：那是 `state_hash` 的定义本身（见 `hash.rs`），断言它永远
//! 成立，等于没断言。

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if data.len() > fuzz::MAX_INPUT {
        return;
    }

    if let Ok(state) = ygg_sim::snapshot::decode(data) {
        // 解码是纯函数：同一份字节能解，就必须每次给出同一个 tick。
        let again = ygg_sim::snapshot::decode(data).expect("同一份字节必须稳定可解");
        assert_eq!(again.tick, state.tick, "同一份字节两次解码给出不同 tick");
    }
});
