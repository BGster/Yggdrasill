-- 精简 mock：只实现 `packs/crawler` 用到的 world 面。
--
-- 与 `packs/example/test/harness.lua` 的区别是「不模拟你没用到的东西」——
-- crawler 只用 component/spawn/get/set/ids/each/each_mut/system/seal/tick/
-- rng/log/isqrt/kv 与 step，所以这里没有 watch、没有事件总线、没有写入追踪。
--
-- 每个用例从 `M.fresh()` 开始：换一个新世界，清掉 `src.*` 的模块缓存，再让入口
-- 重新装配一遍。没有这一步，用例之间会互相污染（世界是全局单例）。

local M = {}

local counts = rawget(_G, "__SELFTEST")
if counts == nil then
  counts = { pass = 0, fail = 0 }
  rawset(_G, "__SELFTEST", counts)
end

local PACK_ROOT = (rawget(_G, "__REPO_ROOT") or ".") .. "/packs/crawler"
local STAGES = { "pre", "rules", "post" }

function M.check(name, body)
  local ok, err = pcall(body)
  if ok then
    counts.pass = counts.pass + 1
  else
    counts.fail = counts.fail + 1
    print(("not ok - %s: %s"):format(name, tostring(err)))
  end
end

function M.eq(got, want, why)
  if got ~= want then
    error(("%s：期望 %s，实际 %s"):format(why, tostring(want), tostring(got)), 2)
  end
end

function M.ok(cond, why)
  if not cond then
    error(why, 2)
  end
end

function M.copy(value)
  if type(value) ~= "table" then
    return value
  end
  local out = {}
  for k, v in pairs(value) do
    out[k] = M.copy(v)
  end
  return out
end

--- 新世界：组件按声明序登记，id 从 1 起单调分配（与内核一致）。
function M.new_world()
  local w = {
    kinds = {},
    order = {},
    rows = {},
    systems = {},
    lines = {},
    rngs = {},
    kv_store = {},
  }
  w.next_id = 1
  w.tick_now = 0
  w.sealed = false

  function w.component(spec)
    w.kinds[#w.kinds + 1] = spec.name
  end

  function w.spawn(values)
    local id = w.next_id
    w.next_id = id + 1
    local row = {}
    for k, v in pairs(values) do
      row[k] = v
    end
    w.rows[id] = row
    w.order[#w.order + 1] = id
    return id
  end

  function w.get(id, name)
    local row = w.rows[id]
    if row == nil then
      return nil
    end
    return row[name]
  end

  function w.set(id, values)
    local row = w.rows[id]
    if row == nil then
      return 0
    end
    local written = 0
    for k, v in pairs(values) do
      row[k] = v
      written = written + 1
    end
    return written
  end

  function w.despawn(id)
    if w.rows[id] == nil then
      return false
    end
    w.rows[id] = nil
    for i = 1, #w.order do
      if w.order[i] == id then
        table.remove(w.order, i)
        break
      end
    end
    return true
  end

  function w.ids(names)
    local out = {}
    for i = 1, #w.order do
      local id = w.order[i]
      local row = w.rows[id]
      local complete = true
      for c = 1, #names do
        if row[names[c]] == nil then
          complete = false
          break
        end
      end
      if complete then
        out[#out + 1] = id
      end
    end
    return out
  end

  function w.each(names, fn)
    for i = 1, #w.order do
      local id = w.order[i]
      local row = w.rows[id]
      local values = {}
      local complete = true
      for c = 1, #names do
        local value = row[names[c]]
        if value == nil then
          complete = false
          break
        end
        values[c] = value
      end
      if complete then
        fn(id, table.unpack(values))
      end
    end
  end

  function w.each_mut(names, fn)
    for i = 1, #w.order do
      local id = w.order[i]
      local row = w.rows[id]
      local values = {}
      local complete = true
      for c = 1, #names do
        local value = row[names[c]]
        if value == nil then
          complete = false
          break
        end
        values[c] = value
      end
      if complete then
        local next_values = table.pack(fn(id, table.unpack(values)))
        for c = 1, #names do
          row[names[c]] = next_values[c]
        end
      end
    end
  end

  function w.system(spec)
    w.systems[#w.systems + 1] = spec
  end

  function w.seal()
    w.sealed = true
  end

  function w.tick()
    return w.tick_now
  end

  function w.rng(stream)
    local seed = w.rngs[stream]
    if seed == nil then
      seed = 2166136261
    end
    seed = (seed * 1103515245 + 12345) % 2147483648
    w.rngs[stream] = seed
    return seed
  end

  function w.log(fmt, ...)
    w.lines[#w.lines + 1] = string.format(fmt, ...)
  end

  function w.isqrt(x)
    return math.floor(math.sqrt(x) * 4294967296)
  end

  w.kv = {}
  function w.kv.get(key)
    return w.kv_store[key]
  end
  function w.kv.set(key, value)
    w.kv_store[key] = value
  end
  function w.kv.delete(key)
    local old = w.kv_store[key]
    w.kv_store[key] = nil
    return old
  end
  function w.kv.keys(prefix)
    local out = {}
    for key in pairs(w.kv_store) do
      if prefix == nil or string.sub(key, 1, #prefix) == prefix then
        out[#out + 1] = key
      end
    end
    table.sort(out)
    return out
  end

  --- 跑 n 个 tick：pre → rules → post，然后 tick+1（与内核同序）。
  function w.step(n)
    for _ = 1, n do
      for s = 1, #STAGES do
        for i = 1, #w.systems do
          local sys = w.systems[i]
          if sys.stage == STAGES[s] then
            sys.run(1, w)
          end
        end
      end
      w.tick_now = w.tick_now + 1
    end
  end

  return w
end

--- 换一个新世界并重新装载入口；返回 `main.lua` 的返回值（含 `commands`）。
function M.fresh()
  for name in pairs(package.loaded) do
    if string.sub(name, 1, 4) == "src." then
      package.loaded[name] = nil
    end
  end
  _G.world = M.new_world()
  _G.ygg = {
    data = function(id)
      local assets = rawget(_G, "__ASSETS")
      if type(assets) ~= "table" or assets[id] == nil then
        error("缺少资源：" .. tostring(id))
      end
      return assets[id]
    end,
  }
  local result = assert(loadfile(PACK_ROOT .. "/src/main.lua"))()
  result.world = _G.world
  return result
end

-- 用例文件（`test/*.lua`）从全局取 harness 的入口——selftest 是 `run_file`
-- 装载 harness、不带返回值，所以只能这样交接。
_G.fresh = M.fresh
_G.copy = M.copy
_G.eq = M.eq
_G.check = M.check
_G.ok = M.ok

-- 入口在 harness 之后立刻被 runner 执行一次，需要一个现成的 world 与 `ygg`。
_G.world = M.new_world()
_G.ygg = {
  data = function(id)
    local assets = rawget(_G, "__ASSETS")
    if type(assets) ~= "table" or assets[id] == nil then
      error("缺少资源：" .. tostring(id))
    end
    return assets[id]
  end,
}

return M
