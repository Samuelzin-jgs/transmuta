"""Run by `cargo test -- --ignored`: the GPU expressions must give what akarin gives."""
import motor
from motor import core, vs

clips = [core.std.BlankClip(format=vs.GRAY16, width=16, height=16, length=1, color=c) for c in (9000, 30000, 31000, 52000)]
for expr in (
    "x x y - 0.9 * + BLUR! z y 3072 - y 3072 + clamp TWEAK! BLUR@ 7168 + TWEAK@ < BLUR@ 2048 + TWEAK@ ?",
    "y z + 2 / AVG! x AVG@ < AVG@ 1024 - x AVG@ > AVG@ 1024 + x ? ?",
    "src0 src1 src2 src3 min min 0 - src1 src2 src3 max max 0 + clamp",
    "x 32768 - dup abs y 32768 - abs > swap 2 * z + z ?",
    "x y z swap2 - + 3 dup1 * -",
):
    got, want = (f.get_frame(0)[0][3, 3] for f in (core.std.Expr(clips, motor.plain_expr(expr)), core.akarin.Expr(clips, expr)))
    assert abs(got - want) <= 1, (expr, got, want)
try:
    motor.plain_expr("x[0,1] 2 *")
    raise SystemExit("should refuse")
except KeyError:
    pass
titles = [f["title"].lower() for f in motor.describe()]
assert len(titles) > 300 and len(set(titles)) == len(titles)
print("ok")
