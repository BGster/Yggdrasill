-- 组件面：名字、声明顺序、生成与扫描。规则不在这里。
--
-- 内核只认列，不认「玩家/怪物/药水」；这些是 `kind` 列的取值约定。声明顺序
-- 即组件 id，装载期固定，重排会让所有存档失效。
--
-- 导演实体（phase/round/actor/kills/deaths）与行动者（pos/hp/atk/kind/moved）
-- 的列不相交：两条各扫各的，谁也不会在对方的结果里出现。

local M = {}

M.POS = "pos"
M.HP = "hp"
M.ATK = "atk"
M.KIND = "kind"
M.MOVED = "moved"

M.PHASE = "phase"
M.ROUND = "round"
M.ACTOR = "actor"
M.KILLS = "kills"
M.DEATHS = "deaths"

M.ACTOR_COLUMNS = { M.POS, M.HP, M.ATK, M.KIND, M.MOVED }
M.DIRECTOR_COLUMNS = { M.PHASE, M.ROUND, M.ACTOR, M.KILLS, M.DEATHS }

M.DIRECTOR = 0
M.PLAYER = 1
M.MONSTER = 2
M.POTION = 3

M.PHASE_PLAYER = 0
M.PHASE_MONSTERS = 1
M.PHASE_SETTLE = 2

M.PLAYER_HP = 12
M.PLAYER_ATK = 3
M.MONSTER_HP = 4
M.MONSTER_ATK = 1
M.POTION_HEAL = 2
M.MAX_HP = 20
M.ONE = 1 << 32 -- Q32.32 的 1.0：`world.isqrt` 的返回值单位

function M.declare()
  world.component{ name = M.POS, kind = "u64" }
  world.component{ name = M.HP, kind = "u8" }
  world.component{ name = M.ATK, kind = "u8" }
  world.component{ name = M.KIND, kind = "u8" }
  world.component{ name = M.MOVED, kind = "u8" }
  world.component{ name = M.PHASE, kind = "u8" }
  world.component{ name = M.ROUND, kind = "u64" }
  world.component{ name = M.ACTOR, kind = "u8" }
  world.component{ name = M.KILLS, kind = "u8" }
  world.component{ name = M.DEATHS, kind = "u8" }
end

function M.spawn_director(host)
  return host.spawn{ phase = M.PHASE_PLAYER, round = 0, actor = 0, kills = 0, deaths = 0 }
end

function M.spawn_player(host, pos)
  return host.spawn{ pos = pos, hp = M.PLAYER_HP, atk = M.PLAYER_ATK, kind = M.PLAYER, moved = 0 }
end

function M.spawn_monster(host, pos)
  return host.spawn{ pos = pos, hp = M.MONSTER_HP, atk = M.MONSTER_ATK, kind = M.MONSTER, moved = 0 }
end

function M.spawn_potion(host, pos)
  return host.spawn{ pos = pos, kind = M.POTION }
end

--- 行动者行（按 eid 升序）+ 顺序表：potions 只有 pos/kind，被列集挡在外面。
function M.units(host)
  local row, order = {}, {}
  host.each(M.ACTOR_COLUMNS, function(id, pos, hp, atk, kind, moved)
    row[id] = { pos = pos, hp = hp, atk = atk, kind = kind, moved = moved }
    order[#order + 1] = id
  end)
  return row, order
end

--- 导演行；没有导演（半拉状态）返回 nil。
function M.director(host)
  local found = nil
  host.each(M.DIRECTOR_COLUMNS, function(id, phase, round, actor, kills, deaths)
    found = { id = id, phase = phase, round = round, actor = actor, kills = kills, deaths = deaths }
  end)
  return found
end

--- `pos → eid` 占位表：每格最多一个实体（导演没有 pos，不参与）。
function M.occupancy(host)
  local taken = {}
  host.each({ M.POS }, function(id, pos)
    taken[pos] = id
  end)
  return taken
end

--- 药水位置表（只用 pos/kind 两列扫描）。
function M.potions(host)
  local out = {}
  host.each({ M.POS, M.KIND }, function(id, pos, kind)
    if kind == M.POTION then
      out[pos] = id
    end
  end)
  return out
end

function M.damage_to(hp, amount)
  local next_hp = hp - amount
  if next_hp < 0 then
    return 0
  end
  return next_hp
end

function M.heal_to(hp, amount)
  local next_hp = hp + amount
  if next_hp > M.MAX_HP then
    return M.MAX_HP
  end
  return next_hp
end

return M
