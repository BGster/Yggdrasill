-- 命令面：宿主 `command` 帧的四条入口（系统外执行，可逐实体读写）。
--
-- 拒绝一律 `(false, 原因)` 且不改状态：宿主的回执就是这句原因，用例也靠
-- 「拒绝后快照不变」钉纪律。命令只在 SETTLE 之外有效——结算是内核的账，
-- 人手插不进去。

local actors = require("src.actors")
local map = require("src.map")

local M = {}

local floor

local function director()
  return actors.director(world)
end

--- 玩家实体；有人倒下但还没重来时返回 nil。
local function player()
  local found = nil
  world.each(actors.ACTOR_COLUMNS, function(id, pos, hp, atk, kind, moved)
    if kind == actors.PLAYER then
      found = { id = id, pos = pos, hp = hp, atk = atk, moved = moved }
    end
  end)
  return found
end

--- 一次玩家动作结束「等人」相位；怪物相位与结算相位原样返回。
local function end_player_phase()
  local d = director()
  if d ~= nil and d.phase == actors.PHASE_PLAYER then
    world.set(d.id, { phase = actors.PHASE_MONSTERS, actor = 0 })
  end
end

local function refusing()
  local d = director()
  return d ~= nil and d.phase == actors.PHASE_SETTLE
end

--- `{ dx, dy }` 正交走一格。
local function move(args)
  if refusing() then
    return false, "move：结算相位不接受命令"
  end
  local me = player()
  if me == nil then
    return false, "move：玩家不在场"
  end
  local dx, dy = args.dx, args.dy
  if
    type(dx) ~= "number"
    or type(dy) ~= "number"
    or math.type(dx) ~= "integer"
    or math.type(dy) ~= "integer"
    or math.abs(dx) + math.abs(dy) ~= 1
  then
    return false, "move：每次只能正交移动一格"
  end
  local x, y = map.decode(me.pos)
  local nx, ny = x + dx, y + dy
  if not map.open(floor, nx, ny) then
    return false, "move：目标格越界或是墙"
  end
  local target = map.encode(nx, ny)
  local blocker = actors.occupancy(world)[target]
  if blocker ~= nil then
    return false, "move：目标格已被 " .. tostring(blocker) .. " 占用"
  end
  world.set(me.id, { pos = target, moved = 1 })
  end_player_phase()
  return true
end

--- `{ target }` 攻击相邻怪物；打死则离场并记一次击杀。
local function attack(args)
  if refusing() then
    return false, "attack：结算相位不接受命令"
  end
  local me = player()
  if me == nil then
    return false, "attack：玩家不在场"
  end
  local target = args.target
  local row, order = actors.units(world)
  local found = row[target]
  if found == nil or found.kind ~= actors.MONSTER then
    return false, "attack：目标不是场上的怪物"
  end
  if map.manhattan(me.pos, found.pos) ~= 1 then
    return false, "attack：目标不相邻"
  end
  world.set(target, { hp = actors.damage_to(found.hp, me.atk) })
  if found.hp - me.atk <= 0 then
    world.despawn(target)
    local d = director()
    if d ~= nil then
      world.set(d.id, { kills = d.kills + 1 })
    end
  end
  end_player_phase()
  return true
end

--- 无参数：原地等一 tick（相位推到怪物）。
local function wait(_)
  if refusing() then
    return false, "wait：结算相位不接受命令"
  end
  if player() == nil then
    return false, "wait：玩家不在场"
  end
  end_player_phase()
  return true
end

--- 无参数：喝掉脚下的药水。
local function quaff(_)
  if refusing() then
    return false, "quaff：结算相位不接受命令"
  end
  local me = player()
  if me == nil then
    return false, "quaff：玩家不在场"
  end
  local potion = actors.potions(world)[me.pos]
  if potion == nil then
    return false, "quaff：脚下没有药水"
  end
  world.set(me.id, { hp = actors.heal_to(me.hp, actors.POTION_HEAL) })
  world.despawn(potion)
  end_player_phase()
  return true
end

function M.install(floor_spec)
  floor = floor_spec
  return { move = move, attack = attack, wait = wait, quaff = quaff }
end

return M
