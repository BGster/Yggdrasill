//! 目标：包镜像装载对任意字节只答 `Ok`/`Err`；装载成功时镜像写回幂等。
//!
//! 镜像是 JSON 文本（`modSource` / `manifest` / `schemas` / `resources` / `modules` /
//! `chunkPaths`）。纯随机字节几乎永远卡在 JSON 语法上，所以这里额外喂一条**以合法
//! 镜像为底、按 `flip_plan` 翻 bit** 的输入——只有它能钻进装载器的语义判定（缺
//! `modSource`、未知键、manifest 不是 UTF-8、schema 文本解析失败）。

#![no_main]

use libfuzzer_sys::fuzz_target;

/// 空转 Mod 的镜像：装载成功、不声明任何组件。
fn valid_image() -> Vec<u8> {
    br#"{"modSource":"-- idle mod: no world declarations","manifest":""}"#.to_vec()
}

fuzz_target!(|data: &[u8]| {
    if data.len() > fuzz::MAX_INPUT {
        return;
    }

    let mut mutated = valid_image();
    for (index, bit) in fuzz::flip_plan(data) {
        // 镜像不是帧：整个字节串都是载荷（没有 digest 尾）。
        if !mutated.is_empty() {
            let at = index % mutated.len();
            mutated[at] ^= 1u8 << bit;
        }
    }

    for input in [data, mutated.as_slice()] {
        if let Ok(loaded) = ygg_host::image::load(input) {
            let text = ygg_host::image::to_image(&loaded).expect("装载成功必须能写回镜像");
            let reloaded =
                ygg_host::image::load(text.as_bytes()).expect("自己写出的镜像必须读得回来");
            assert_eq!(
                ygg_host::image::to_image(&reloaded).expect("二次写回"),
                text,
                "镜像规范化必须幂等"
            );
        }
    }
});
