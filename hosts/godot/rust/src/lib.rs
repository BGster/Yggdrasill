//! Godot 宿主（GDExtension）：把 `ygg/1` 的字节面挂到引擎上。
//!
//! 这里没有规则、没有世界、没有渲染——只有 `ygg_host::Session` 的三件事：
//! 装包、收发帧、取快照字节。渲染与输入属于宿主工程（`project/`），
//! 引擎不感知内核内部结构，内核也不感知引擎存在。

use godot::prelude::*;
use ygg_host::Session;

/// GDExtension 入口（`gdext_rust_init` 由此宏生成，名字须与 .gdextension 对齐）。
struct YggExtension;

#[gdextension]
unsafe impl ExtensionLibrary for YggExtension {}

#[derive(GodotClass)]
#[class(base=RefCounted, init)]
struct YggHost {
    session: Option<Session>,
    error: String,
}

#[godot_api]
impl YggHost {
    /// 用宿主镜像（`--example image` 的产物 JSON 文本）开一个会话。
    #[func]
    fn open_image(&mut self, image: GString) -> bool {
        match Session::from_image(image.to_string().as_bytes()) {
            Ok(session) => {
                self.session = Some(session);
                self.error.clear();
                true
            }
            Err(reason) => {
                self.error = reason;
                false
            }
        }
    }

    /// 收一帧 JSON，答回帧数组（与 `YggSession::handle` 同一形状）。
    #[func]
    fn handle(&mut self, message: GString) -> GString {
        let Some(session) = self.session.as_mut() else {
            self.error = "会话尚未打开".to_owned();
            return GString::new();
        };
        GString::from(&session.handle_json(&message.to_string()))
    }

    /// 当前世界的快照字节（协议 `snapshot` 应答同源）。
    #[func]
    fn snapshot(&mut self) -> PackedByteArray {
        let Some(session) = self.session.as_ref() else {
            self.error = "会话尚未打开".to_owned();
            return PackedByteArray::new();
        };
        match session.snapshot_bytes() {
            Ok(bytes) => PackedByteArray::from(bytes.as_slice()),
            Err(error) => {
                self.error = format!("{error:?}");
                PackedByteArray::new()
            }
        }
    }

    /// 上一次失败的原文（成功调用会清空）。
    #[func]
    fn last_error(&self) -> GString {
        GString::from(&self.error)
    }
}
