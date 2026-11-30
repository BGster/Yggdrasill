//! 目标：`ygg/1` 协议信封对任意文本只答 `Ok`/`Err`；能解的信封必须能再编码回来。
//!
//! `decode` 是 `serde_json::from_str::<Message>` 加一层 `strict` 模块的整数/令牌校验。
//! 崩溃面在三处：serde 的 `deny_unknown_fields`、`strict` 里把 `serde_json::Number`
//! 当 `u64`/`i64` 取（浮点必须被拒而不是 panic）、以及 `command.args` 这个任意 JSON 树。
//!
//! 断言 `decode → encode → decode` 逐值相等：这是信封层的核心不变量，也是属性测试
//! `decoded_message_roundtrips` 那一条的 fuzz 版。

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if data.len() > fuzz::MAX_INPUT {
        return;
    }

    // 协议帧是 UTF-8 文本；非 UTF-8 只可能走「坏 JSON ⇒ Error 帧」一条路。
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };

    if let Ok(message) = ygg_host::proto::decode(text) {
        let encoded = ygg_host::proto::encode(&message).expect("解出来的信封必须能编码");
        let again = ygg_host::proto::decode(&encoded).expect("自己编出的信封必须解得回来");
        assert_eq!(again, message, "decode → encode → decode 漂移");
    }
});
