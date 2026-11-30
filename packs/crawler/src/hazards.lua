-- 结算面（Post）：拾药、倒下重来、饥饿、刷怪刷药、清行动标记。
--
-- 只在 `phase == SETTLE` 动手：一个回合的账在怪物都动完之后一次算清，这样
-- 「谁死」与「谁刷」不会互相看着对方半截的状态做决定。
--
-- 刷怪刷药用 `crawler.spawn` / `crawler.potion` 两条命名流，落点从「可通行且
-- 没人站」的格子里取——同种子同结果，与楼层里原有布局无关。

local actors = require("src.actors")
local map = require("src.map")

local M = {}

local floor
local log

local STARVE_EVERY = 8
local SPAWN_MONSTER_EVERY = 4
local SPAWN_POTION_EVERY = 6
local MAX_MONSTERS = 6
local MAX_POTIONS = 3

local function settle(_, ctx)
  local d = actors.director(ctx)
  if d == nil or d.phase ~= actors.PHASE_SETTLE then
    return
  end
  local row, order = actors.units(ctx)
  local player, player_pos, monsters = nil, nil, 0
  for i = 1, #order do
    local u = row[order[i]]
    if u.kind == actors.PLAYER then
      player, player_pos = order[i], u.pos
    elseif u.kind == actors.MONSTER then
      monsters = monsters + 1
    end
  end

  local potions, potion_count = {}, 0
  ctx.each({ actors.POS, actors.KIND }, function(id, pos, kind)
    if kind == actors.POTION then
      potions[pos] = id
      potion_count = potion_count + 1
    end
  end)

  local taken = {}
  for i = 1, #order do
    taken[row[order[i]].pos] = order[i]
  end
  for pos in pairs(potions) do
    taken[pos] = potions[pos]
  end

  local hp_writes = {}
  local died = false
  if player ~= nil then
    local hp = row[player].hp
    local potion = potions[player_pos]
    if potion ~= nil then
      hp = actors.heal_to(hp, actors.POTION_HEAL)
      ctx.despawn(potion)
      log("crawler: 拾药，hp=%d", hp)
    end
    if hp == 0 then
      died = true
    elseif d.round % STARVE_EVERY == 0 and hp > 1 then
      hp = hp - 1
    end
    if not died and hp ~= row[player].hp then
      hp_writes[player] = hp
    end
  end

  if died then
    ctx.despawn(player)
    ctx.spawn{ pos = map.encode(floor.start.x, floor.start.y), hp = actors.PLAYER_HP,
      atk = actors.PLAYER_ATK, kind = actors.PLAYER, moved = 0 }
    ctx.each_mut({ actors.DEATHS }, function()
      return d.deaths + 1
    end)
    log("crawler: 倒下，重来（第 %d 次）", d.deaths + 1)
  end

  if not died and next(hp_writes) ~= nil then
    ctx.each_mut({ actors.HP }, function(id, hp)
      return hp_writes[id] or hp
    end)
  end

  if d.round % SPAWN_MONSTER_EVERY == 0 and monsters < MAX_MONSTERS then
    local pos = map.pick_free(floor, taken, ctx.rng("crawler.spawn"))
    if pos ~= nil then
      ctx.spawn{ pos = pos, hp = actors.MONSTER_HP, atk = actors.MONSTER_ATK, kind = actors.MONSTER, moved = 0 }
      taken[pos] = true
    end
  end

  if d.round % SPAWN_POTION_EVERY == 0 and potion_count < MAX_POTIONS then
    local pos = map.pick_free(floor, taken, ctx.rng("crawler.potion"))
    if pos ~= nil then
      ctx.spawn{ pos = pos, kind = actors.POTION }
    end
  end

  ctx.each_mut({ actors.MOVED }, function()
    return 0
  end)
end

function M.install(floor_spec, log_fn)
  floor = floor_spec
  log = log_fn
  world.system{
    name = "hazards.settle",
    stage = "post",
    writes = { actors.HP, actors.MOVED, actors.PHASE, actors.DEATHS, actors.KIND, actors.POS },
    run = settle,
  }
end

return M
