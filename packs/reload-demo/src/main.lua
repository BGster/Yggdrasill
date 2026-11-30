-- 热重载演示包：一个组件 + 一个每 tick 掉血的系统。
--
-- 存在的理由是给 `reload` 一个能肉眼核对的最小世界：只改一行 `DAMAGE` 常量就换了
-- 规则，而世界（tick、实体、当前 hp）必须原样保留。

local DAMAGE = 1

world.component{ name = "hp", kind = "i64" }
world.system{
  name = "decay",
  stage = "rules",
  reads = { "hp" },
  writes = { "hp" },
  run = function(dt, ctx)
    ctx.each_mut({ "hp" }, function(id, hp) return hp - DAMAGE end)
  end,
}
world.spawn{ hp = 100 }
world.spawn{ hp = 100 }
world.seal()
return {}
