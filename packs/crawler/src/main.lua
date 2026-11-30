-- 装配入口：声明列 → 读楼层 → 摆导演/玩家/怪物/药水 → 装三段系统 → 封盘 → 交命令。
--
-- 内核不认识「楼层」「回合」「药水」，这里也不解释——它只看到 10 个列与三条系统。
-- 规则一行都不在 main：地图在 map.lua、状态机在 fsm.lua、怪物在 monsters.lua、
-- 结算在 hazards.lua、命令在 commands.lua。

local actors = require("src.actors")
local commands = require("src.commands")
local fsm = require("src.fsm")
local hazards = require("src.hazards")
local map = require("src.map")
local monsters = require("src.monsters")

local FLOOR_ID = "ygg:crawler/floor"

actors.declare()

local floor = ygg.data(FLOOR_ID)
actors.spawn_director(world)
actors.spawn_player(world, map.encode(floor.start.x, floor.start.y))

for i = 1, #floor.monsters do
  local m = floor.monsters[i]
  actors.spawn_monster(world, map.encode(m.x, m.y))
end

for i = 1, #floor.potions do
  local p = floor.potions[i]
  actors.spawn_potion(world, map.encode(p.x, p.y))
end

fsm.install()
monsters.install(floor, world.isqrt)
hazards.install(floor, world.log)

world.seal()

return { commands = commands.install(floor) }
