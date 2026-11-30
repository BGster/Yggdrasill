-- 回合状态机：这一 tick 轮到谁。
--
-- 三个状态全在导演实体的 `phase` 列上：PLAYER（等人下命令）→ MONSTERS（逐个
-- 怪物行动）→ SETTLE（结算与刷怪）。`round` 只在 SETTLE 收尾时 +1，`actor`
-- 是「本回合轮到第几只怪物」——怪物数每回合都会变，所以用下标而不是 id。
--
-- 为什么在 `pre`：`actor` 既要被这里清零、又要被 `monsters.act` 递增；同阶段
-- 两系统写同一列会被封盘检查拒掉，跨阶段没有这个问题。

local actors = require("src.actors")

local M = {}

local function advance(_, ctx)
  local d = actors.director(ctx)
  if d == nil then
    return
  end
  if d.phase == actors.PHASE_SETTLE then
    local round = d.round + 1
    ctx.each_mut({ actors.PHASE, actors.ROUND, actors.ACTOR }, function()
      return actors.PHASE_MONSTERS, round, 0
    end)
    return
  end
  if d.phase == actors.PHASE_PLAYER then
    ctx.each_mut({ actors.PHASE, actors.ACTOR }, function()
      return actors.PHASE_MONSTERS, 0
    end)
  end
end

function M.install()
  world.system{
    name = "fsm.advance",
    stage = "pre",
    writes = { actors.PHASE, actors.ROUND, actors.ACTOR },
    run = advance,
  }
end

return M
