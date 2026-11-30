-- `packs/crawler` 的规则用例：地图、装配面、回合状态机、四类命令的前置条件、
-- 以及「两次独立装配 30 tick 后逐格一致」。
--
-- 全局 `fresh/copy/eq/ok` 由 `test/harness.lua` 注入（selftest 先跑 harness）。

local actors = require("src.actors")
local commands = require("src.commands")

local floor = rawget(_G, "__ASSETS")["ygg:crawler/floor"]

check("楼层形状：5 个房间拼成 9×7，可通行 24 格", function()
  local map = require("src.map")
  eq(floor.width, 9, "宽")
  eq(floor.height, 7, "高")
  eq(#map.cells(floor), 24, "可通行格数")
  eq(map.open(floor, floor.start.x, floor.start.y), true, "起点可站立")
  eq(map.open(floor, 0, 0), false, "角落是岩石")
end)

check("装配面：1 个导演 + 1 名玩家 + 若干怪物与药水，10 列封盘", function()
  local w = fresh().world
  ok(w.sealed, "入口应封盘")
  local directors = w.ids(actors.DIRECTOR_COLUMNS)
  eq(#directors, 1, "导演实体数")
  local player = w.ids({ actors.POS, actors.KIND })
  eq(#player, 1 + #floor.monsters + #floor.potions, "有位置的实体数（玩家+怪物+药水）")
  local kinds = {}
  for i = 1, #player do
    kinds[w.get(player[i], actors.KIND)] = (kinds[w.get(player[i], actors.KIND)] or 0) + 1
  end
  eq(kinds[actors.PLAYER], 1, "玩家数")
  eq(kinds[actors.MONSTER], #floor.monsters, "怪物数")
  eq(kinds[actors.POTION], #floor.potions, "药水数")
  eq(#w.kinds, 10, "列数")
end)

check("回合状态机：PLAYER → MONSTERS → SETTLE → 新回合", function()
  local w = fresh().world
  local d = w.ids(actors.DIRECTOR_COLUMNS)[1]
  eq(w.get(d, actors.PHASE), actors.PHASE_PLAYER, "开局等人下命令")
  w.step(1)
  eq(w.get(d, actors.PHASE), actors.PHASE_MONSTERS, "一 tick 后轮到怪物")
  local guard = 0
  while w.get(d, actors.PHASE) ~= actors.PHASE_SETTLE and guard < 20 do
    w.step(1)
    guard = guard + 1
  end
  eq(w.get(d, actors.PHASE), actors.PHASE_SETTLE, "每只怪物行动一次后进入结算")
  w.step(1)
  eq(w.get(d, actors.PHASE), actors.PHASE_MONSTERS, "结算完开新回合，轮到怪物")
  eq(w.get(d, actors.ROUND), 1, "回合数 +1")
  eq(w.get(d, actors.ACTOR), 1, "新回合里第一只怪物已行动（actor 从 0 递增到 1）")
end)

check("命令 move：正交一格放行，斜走/越界/岩石拒绝", function()
  local ctx = fresh()
  local hand = ctx.commands
  local p = ctx.world.ids({ actors.POS, actors.KIND })
  local player
  for i = 1, #p do
    if ctx.world.get(p[i], actors.KIND) == actors.PLAYER then
      player = p[i]
    end
  end
  local ok1, why1 = hand.move({ dx = 1, dy = 1 })
  eq(ok1, false, "斜走应拒")
  ok(type(why1) == "string" and #why1 > 0, "拒绝要给原因")
  local ok2 = hand.move({ dx = 0, dy = 1 })
  eq(ok2, false, "走进岩石应拒")
  local ok3 = hand.move({ dx = 1, dy = 0 })
  eq(ok3, true, "正交一格应放行")
  eq(ctx.world.get(player, actors.MOVED), 1, "放行后打 moved 标记")
end)

check("命令 attack：只有相邻怪物能打，击杀加 kills", function()
  local ctx = fresh()
  local hand = ctx.commands
  local w = ctx.world
  local p = w.ids({ actors.POS, actors.KIND })
  for i = 1, #p do
    if w.get(p[i], actors.KIND) == actors.PLAYER then
      local pid = p[i]
      local far = w.ids({ actors.POS, actors.KIND })
      local monster
      for j = 1, #far do
        if w.get(far[j], actors.KIND) == actors.MONSTER then
          monster = far[j]
        end
      end
      local ok1, why1 = hand.attack({ target = monster })
      eq(ok1, false, "隔空攻击应拒（" .. tostring(why1) .. "）")
      w.set(monster, { [actors.POS] = w.get(pid, actors.POS) + 1000, [actors.HP] = 1 })
      local ok2 = hand.attack({ target = monster })
      eq(ok2, true, "贴身打 1 hp 的怪应放行")
      eq(w.get(monster, actors.HP), nil, "打死的怪已移除")
      local d = w.ids(actors.DIRECTOR_COLUMNS)[1]
      eq(w.get(d, actors.KILLS), 1, "kills +1")
      return
    end
  end
  error("找不到玩家实体")
end)

check("结算阶段拒绝一切命令", function()
  local ctx = fresh()
  local w = ctx.world
  local d = w.ids(actors.DIRECTOR_COLUMNS)[1]
  local guard = 0
  while w.get(d, actors.PHASE) ~= actors.PHASE_SETTLE and guard < 20 do
    w.step(1)
    guard = guard + 1
  end
  eq(w.get(d, actors.PHASE), actors.PHASE_SETTLE, "应已进入结算")
  local accepted, why = ctx.commands.wait({})
  eq(accepted, false, "结算阶段应拒")
  ok(type(why) == "string" and #why > 0, "拒绝要给原因")
end)

check("两次独立装配 30 tick 后逐格一致（世界是确定的）", function()
  local function snapshot()
    local w = fresh().world
    w.step(30)
    local out = {}
    local ids = w.ids({ actors.POS })
    for i = 1, #ids do
      local id = ids[i]
      out[#out + 1] = table.concat({
        id,
        w.get(id, actors.POS),
        w.get(id, actors.KIND),
        w.get(id, actors.HP) or -1,
      }, ",")
    end
    table.sort(out)
    return table.concat(out, "|")
  end
  local a = snapshot()
  local b = snapshot()
  eq(a, b, "同种子的两次装配应逐格一致")
end)
