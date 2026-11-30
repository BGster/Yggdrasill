-- 怪物面：每 tick 恰好一只怪物行动——贴身就打，闻得到（≤4 格）就追，闻不到就乱走。
--
-- 谁动由导演的 `actor` 决定（`round` 内逐只轮转），追谁由 Manhattan 距离决定；
-- 只有「几个邻格一样近」才掷 `crawler.step`。距离比较用 `ctx.isqrt`：内核没有
-- `math.sqrt`，定量比较只有这一个入口。

local actors = require("src.actors")
local map = require("src.map")

local M = {}

local floor
local isqrt

local SMELL = 4 * actors.ONE

--- 严格更近的可通行空格；并列时用命名流定序（同种子同结果）。
local function step_toward(ctx, me, taken, goal, stream)
  local fx, fy = map.decode(me.pos)
  local best, candidates = nil, {}
  for i = 1, #map.DIRS do
    local d = map.DIRS[i]
    local x, y = fx + d.dx, fy + d.dy
    if map.open(floor, x, y) then
      local pos = map.encode(x, y)
      if taken[pos] == nil then
        local dist = map.manhattan(pos, goal)
        local cur = map.manhattan(me.pos, goal)
        if dist < cur then
          if best == nil or dist < best then
            best, candidates = dist, { pos }
          elseif dist == best then
            candidates[#candidates + 1] = pos
          end
        end
      end
    end
  end
  if best == nil then
    return nil
  end
  if #candidates == 1 then
    return candidates[1]
  end
  return candidates[ctx.rng(stream) % #candidates + 1]
end

--- 乱走：任何一个可通行空格，并列时用命名流定序；四面皆堵返回 nil。
local function wander(ctx, me, taken)
  local fx, fy = map.decode(me.pos)
  local open = {}
  for i = 1, #map.DIRS do
    local d = map.DIRS[i]
    local x, y = fx + d.dx, fy + d.dy
    if map.open(floor, x, y) then
      local pos = map.encode(x, y)
      if taken[pos] == nil then
        open[#open + 1] = pos
      end
    end
  end
  if #open == 0 then
    return nil
  end
  return open[ctx.rng("crawler.idle") % #open + 1]
end

local function act(_, ctx)
  local d = actors.director(ctx)
  if d == nil or d.phase ~= actors.PHASE_MONSTERS then
    return
  end
  local row, order = actors.units(ctx)
  local monsters, player = {}, nil
  for i = 1, #order do
    local u = row[order[i]]
    if u.kind == actors.MONSTER then
      monsters[#monsters + 1] = order[i]
    elseif u.kind == actors.PLAYER then
      player = order[i]
    end
  end
  if #monsters == 0 or player == nil then
    ctx.each_mut({ actors.PHASE }, function()
      return actors.PHASE_SETTLE
    end)
    return
  end

  local me_id = monsters[d.actor % #monsters + 1]
  local me = row[me_id]
  local me_view = row[player]
  local taken = {}
  for i = 1, #order do
    taken[row[order[i]].pos] = order[i]
  end

  local dx, dy = map.dxdy(me.pos, me_view.pos)
  local dist = isqrt(dx * dx + dy * dy)
  local target = nil
  local attacked = false
  if dist <= actors.ONE then
    attacked = true
  elseif dist <= SMELL then
    target = step_toward(ctx, me, taken, me_view.pos, "crawler.step")
  else
    target = wander(ctx, me, taken)
  end

  ctx.each_mut({ actors.POS, actors.MOVED }, function(id, pos, moved)
    if id ~= me_id then
      return pos, moved
    end
    return target or pos, 1
  end)

  if attacked and me_view.hp > 0 then
    ctx.each_mut({ actors.HP }, function(id, hp)
      if id ~= player then
        return hp
      end
      return actors.damage_to(hp, me.atk)
    end)
  end

  local next_actor = d.actor + 1
  local phase = actors.PHASE_MONSTERS
  if next_actor >= #monsters then
    phase = actors.PHASE_SETTLE
  end
  ctx.each_mut({ actors.ACTOR, actors.PHASE }, function()
    return next_actor, phase
  end)
end

function M.install(floor_spec, isqrt_fn)
  floor = floor_spec
  isqrt = isqrt_fn
  world.system{
    name = "monsters.act",
    stage = "rules",
    writes = { actors.POS, actors.HP, actors.MOVED, actors.ACTOR, actors.PHASE },
    run = act,
  }
end

return M
