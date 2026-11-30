//! 目标：会话的 JSON 入口 `Session::handle_json` 对任意文本只答一个合法帧数组。
//!
//! 这是宿主真正对外的一层：客户端发来什么就可能是什么（半截 JSON、错字段、未知变体、
//! 巨大 `command.args`）。文档承诺两件事——**永远至少回一帧**、**坏 JSON 也回
//! `Message::Error` 而非断连**——这里逐字校验。
//!
//! 只喂以 `{` 开头的输入：会话构造是这条路上最贵的部分，而不以 `{` 开头的文本只可能
//! 走到「坏 JSON ⇒ Error 帧」这一条已经确定的分支。

#![no_main]

use libfuzzer_sys::fuzz_target;

/// 空转 Mod 的镜像（装载成功、不声明任何组件）。
const IMAGE: &[u8] = br#"{"modSource":"-- idle mod: no world declarations","manifest":""}"#;

fuzz_target!(|data: &[u8]| {
    if data.len() > fuzz::MAX_INPUT || data.first() != Some(&b'{') {
        return;
    }
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };

    let Ok(mut session) = ygg_host::Session::from_image(IMAGE) else {
        panic!("空转镜像必须每次都能装载");
    };

    let reply = session.handle_json(text);
    let frames: serde_json::Value = serde_json::from_str(&reply).expect("回复必须是一段合法 JSON");
    let frames = frames.as_array().expect("回复必须是帧数组");
    assert!(!frames.is_empty(), "回复至少要有一帧");

    // 坏的输入必须回 `Error` 帧，而不是空数组或崩溃。
    if ygg_host::proto::decode(text).is_err() {
        assert!(
            frames
                .iter()
                .any(|frame| frame.get("type").and_then(|t| t.as_str()) == Some("error")),
            "解不开的请求必须回 error 帧：{reply}"
        );
    }
});
