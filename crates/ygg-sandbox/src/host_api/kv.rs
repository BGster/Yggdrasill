//! `ygg.kv.*` 即席状态面:core 把关方法(`KvStore::get/set/remove` + `iter`),
//! 门拒绝为可读 mlua 错误(S-25 批三自 host_api 单文件迁出;原文居 install() 装配体)。
use std::cell::RefCell;
use std::rc::Rc;

use mlua::{Error, Lua, Table, Value as LuaValue};

use super::{value_from_lua, value_to_lua, HostState};

/// `ygg.kv.*` 注册(即席状态写 + 键空间遍历;原文迁入)。
pub(super) fn install_kv(
    lua: &Lua,
    state: &Rc<RefCell<HostState>>,
    ygg: &Table,
) -> Result<(), Error> {
    // ---- ygg.kv.*（即席状态写：core 把关方法，门拒绝为可读 mlua 错误；
    //      句柄经 HostState.handles 现取现用，字段即真实读取面）----
    let kv_table = lua.create_table()?;
    let kv_get = Rc::clone(state);
    kv_table.raw_set(
        "get",
        lua.create_function(move |lua, key: String| -> Result<LuaValue, Error> {
            let kv = Rc::clone(&kv_get.borrow().handles.kv);
            let found = kv.borrow().get(&key).cloned();
            Ok(match found {
                Some(v) => value_to_lua(lua, &v)?,
                None => LuaValue::Nil, // get-miss = nil（D-S9-2 marshal 规则）
            })
        })?,
    )?;
    let kv_set = Rc::clone(state);
    kv_table.raw_set(
        "set",
        lua.create_function(
            move |_, (key, payload): (String, LuaValue)| -> Result<(), Error> {
                let value = value_from_lua(&payload)?;
                let kv = Rc::clone(&kv_set.borrow().handles.kv);
                let outcome = kv
                    .borrow_mut()
                    .set(key.clone(), value)
                    .map_err(|e| Error::runtime(e.to_string()));
                outcome
            },
        )?,
    )?;
    let kv_delete = Rc::clone(state);
    kv_table.raw_set(
        "delete",
        lua.create_function(move |lua, key: String| -> Result<LuaValue, Error> {
            // 返回**被删的值**而不是 bool：`false` 是合法存储值，bool 返回就分不出
            // 「删掉了一个 false」与「这个键本来就不存在」；顺带省掉调用方一次
            // `get`——删除通常就是为了拿旧值。
            //
            // `remove` 只在真正命中时推进 revision——与 set 的幂等口径同源：
            // 删一个不存在的键同样什么都没改变。
            let kv = Rc::clone(&kv_delete.borrow().handles.kv);
            let removed = kv.borrow_mut().remove(&key);
            Ok(match removed {
                Some(v) => value_to_lua(lua, &v)?,
                None => LuaValue::Nil, // miss = nil（与 get-miss 同形的唯一约定）
            })
        })?,
    )?;
    let kv_keys = Rc::clone(state);
    kv_table.raw_set(
        "keys",
        lua.create_function(move |lua, prefix: Option<String>| -> Result<Table, Error> {
            // `nil` 与 `""` 同义（都是「无前缀」）：Lua 调用方不必为「全部」
            // 写一个特殊分支，`starts_with("")` 对任何键都为真。
            let prefix = prefix.unwrap_or_default();
            let kv = Rc::clone(&kv_keys.borrow().handles.kv);
            let entries = kv.borrow();
            // 过滤与保序**都在 Rust 侧**：`BTreeMap` 的迭代序（UTF-8 字节序）是
            // native 与 wasm 唯一共有的同一序；Lua 的 `table.sort` 走 `strcoll`，
            // 受 locale 影响，在这里补一次排序就会让两个宿主分叉。
            //
            // `Value` 没有数组变体，所以逐个写进新建的 `mlua::Table`（`1..=n`);
            // 容量按键数预留，前缀只可能让实际条数更少。
            let out = lua.create_table_with_capacity(entries.len(), 0)?;
            let mut n = 0usize;
            for (key, _) in entries.iter() {
                if key.starts_with(&prefix) {
                    n += 1;
                    out.raw_set(n, key)?;
                }
            }
            Ok(out)
        })?,
    )?;
    ygg.raw_set("kv", kv_table)?;

    Ok(())
}
