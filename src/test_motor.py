"""Run by `cargo test -- --ignored`: the GPU expressions must give what akarin gives."""
import json
import sys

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
nnedi3 = next(f for f in motor.describe() if f["key"] == "znedi3.nnedi3")["params"]
assert next(p for p in nnedi3 if p["name"] == "dh")["values"] == ["0 = off", "1 = on"]
for f in motor.describe():
    for p in f["params"]:
        if "range" not in p:
            continue
        low, high, step = p["range"]
        try:
            default = float(p["default"] or low)
        except ValueError:
            default = low
        assert low <= default <= high and 0 < step <= high - low, (f["key"], p)
filters = {f["key"]: f for f in motor.describe()}
for f in filters.values():
    for p in f["params"]:
        assert p["label"] and len(p["tip"]) > 3, (f["key"], p)
        # A slider that goes below 0 needs a reason: this one came from an end below 1.
        assert not ("range" in p and p["range"][0] < 0 and p["range"][1] < 1), (f["key"], p)
noise = core.grain.Add(core.std.BlankClip(format=vs.YUV420P8, width=352, height=256, length=8, color=(100, 120, 130)), var=20, uvar=10)
noise = core.std.SetFrameProps(core.std.SetFieldBased(noise, 0), _Matrix=6)
suggested = json.load(open(__file__.replace("test_motor.py", "presets.json"), encoding="utf-8"))
motor.apply(noise, "neo_fft.FFT3D", {"bh": "25", "oh": "16"}).get_frame(0)
about = dict(suggested["filters"])
for key, f in about.items():
    names = {p["name"] for p in filters[key]["params"]}
    for args in ({}, *dict(f["presets"]).values()):
        assert set(args) | set(f["main"]) <= names, (key, args)
        for p in filters[key]["params"]:
            if "range" in p and p["name"] in args:
                assert all(p["range"][0] <= float(n) <= p["range"][1] for n in args[p["name"]].strip("()").split(",")), (key, p, args)
        if key != "QTGMC":
            source = core.std.SetFieldBased(noise, 2) if filters[key]["tab"] == "Deinterlacing" else noise
            motor.apply(source, key, dict(args)).get_frame(3)
for name, _, steps in suggested["recipes"]:
    assert all(p in dict(about[key]["presets"]) for key, p in steps), name
left = core.std.BlankClip(format=vs.YUV420P8, width=160, height=64, length=1, color=(100, 128, 128))
edge = core.std.StackHorizontal([left, core.std.BlankClip(left, color=(200, 60, 60))])
flip = lambda c: core.std.Transpose(c)
for tilt, name in ((lambda c: c, "horizontal"), (flip, "vertical")):
    for by, move, want in (("4", "both", (160, 164, 164)), ("-4", "U", (160, 156, 160)), ("3", "V", (160, 160, 163))):
        frame = tilt(motor.apply(tilt(edge), "YCDelay", {name: by, "move": move})).get_frame(0)
        for p, x in enumerate(want):
            row = [float(frame[p][10, i]) for i in range(frame[p].shape[1])]
            half, step = (row[0] + row[-1]) / 2, frame.width // len(row)
            i = next(i for i, v in enumerate(row) if (v > half) != (row[0] > half))
            # Where the line between the middles of two pixels crosses the half.
            at = (i - 1 + (row[i - 1] - half) / (row[i - 1] - row[i]) + 0.5) * step
            assert abs(at - x) < 0.6, (name, by, move, p, at)
titles = [f["title"].lower() for f in motor.describe()]
assert len(titles) > 300 and len(set(titles)) == len(titles)
fields = core.std.SetFieldBased(core.std.BlankClip(format=vs.YUV420P8, width=128, height=96, length=4, color=(90, 128, 128)), 2)
for preset in motor.PRESETS:
    for gpu in (False, True):
        out = motor.qtgmc(fields, gpu=gpu, preset=preset)
        out = core.std.GPUDownload(out)
        assert (len(out), out.format.id) == (4, fields.format.id) and abs(out.get_frame(1)[0][50, 60] - 90) <= 1, (preset, gpu)
for key in ("bwdif.Bwdif", "znedi3.nnedi3", "eedi3m.EEDI3"):
    assert len(motor.apply(fields, key, {})) == 8 and len(motor.apply(fields, key, {"field": "1"})) == 4, key
assert next(p for p in motor.describe()[0]["params"] if p["name"] == "analyze__blksize")["default"] == ""
# "Apply to" means the same for every filter, whatever the plugin wants to be told.
colour = core.grain.Add(core.std.BlankClip(format=vs.YUV420P8, width=192, height=128, length=8, color=(110, 120, 130)), var=80, uvar=80, seed=3)
for key in ("rdfl.ReduceFlicker", "vcm.SaltPepper", "vcm.Veed", "zsmooth.TTempSmooth", "zsmooth.Cnr4", "placebo.Deband"):
    if key not in filters or key == "placebo.Deband" and (sys.platform == "darwin" or not motor.card()) or "planes" not in {p["name"] for p in filters[key]["params"]}:
        continue
    for given, want in (("0", [0]), ("1,2", [1, 2])):
        done = motor.apply(colour, key, {"planes": given})
        changed = [n for n in range(3) if core.std.PlaneStats(colour, done, n).get_frame(4).props.PlaneStatsDiff > 0]
        assert changed == want, (key, given, changed)

# Filters that look for cuts find them marked.
for key in ("zsmooth.Cnr4", "zsmooth.TemporalMedian", "zsmooth.TemporalSoften", "neo_smo.Cnr4", "focus2.TemporalSoften2"):
    if key in filters:
        motor.apply(colour, key, {}).get_frame(0)
# The filters made here, on a still picture that is shaken, dirtied or noisy.
soft = core.std.BoxBlur(core.grain.Add(core.std.BlankClip(format=vs.YUV420P8, width=400, height=300, length=1, color=(120, 120, 140)), var=900, seed=1), hradius=2, vradius=2)
at = lambda x, y: core.std.CropAbs(soft, 320, 240, 40 + x, 30 + y)
still = core.std.AssumeFPS(at(0, 0) * 24, fpsnum=25)
far = lambda a, b, n=10: core.std.PlaneStats(a, b).get_frame(n).props.PlaneStatsDiff * 255


def shake(c):
    found = core.mv.DepanEstimate(c, trust=0, dxmax=40, dymax=40)
    return sum(abs(found.get_frame(n).props[k]) for n in range(5, 20) for k in ("Depan_dx", "Depan_dy"))


shaken = core.std.AssumeFPS(core.std.Splice([at(n * 7 % 5 * 2 - 4, n * 5 % 7 * 2 - 6) for n in range(24)]), fpsnum=25)
assert shake(motor.apply(shaken, "Stabilize", {})) < shake(shaken) / 3
spot = core.std.AddBorders(core.std.BlankClip(still, width=12, height=12, length=1, color=(235, 128, 128)), 100, 208, 80, 148)
dirty = core.std.Splice([still[:10], core.std.MaskedMerge(still[10], spot, core.std.Expr(core.std.ShufflePlanes(spot, 0, vs.GRAY), "x 200 > 255 0 ?")), still[11:]])
assert far(still, dirty) > 0.15 and far(still, motor.apply(dirty, "SpotLess", {})) < far(still, dirty) / 20
noisy = core.grain.Add(still, var=10, uvar=6, seed=5)
for given in ({}, {"interlaced": "true"}, {"prefilter": "gauss"}, {"contrasharp": "false"}):
    assert far(still, motor.apply(noisy, "SMDegrain", given)) < 0.8 * far(still, noisy), given
wide = core.std.BoxBlur(core.grain.Add(core.std.BlankClip(still, length=2), var=3000, uvar=3000, seed=1), hradius=4, vradius=4, hpasses=2, vpasses=2)
timed = core.std.FrameEval(still, lambda n: core.std.SetFrameProps(still, _AbsoluteTime=100 + n / 25))
assert [len(motor.begin(timed, t)) for t in (100, 100.08, 0, 500)] == [24, 22, 24, 24]
# Enlarged, the picture stays where it is, on the card as on the processor; also when only one side grows.
soft = core.std.BoxBlur(wide, hradius=8, vradius=8, hpasses=2, vpasses=2)
half = core.resize.Spline36(soft, soft.width // 2, soft.height // 2)
for gpu in (False, True):
    done = motor.enlarge(half, soft.width, soft.height, gpu=gpu)
    moved = [far(core.resize.Spline36(done, src_left=x, src_top=y), soft, 0) for x, y in ((0, 0), (0.5, 0), (-0.5, 0), (0, 0.5), (0, -0.5))]
    assert min(moved) == moved[0], (gpu, moved)
for size in ((half.width * 3, half.height - 8), (half.width - 8, half.height - 8), (half.width * 4 + 2, half.height * 3 + 2)):
    done = motor.enlarge(core.std.SetFieldBased(half, 2), *size, gpu=True)
    assert (done.get_frame(0).width, done.height, done.format.id) == (*size, half.format.id)
for method in ("daa", "santiag"):
    # The picture stays where it is.
    done = motor.apply(wide, "Antialias", {"method": method})
    moved = [far(done, core.resize.Spline36(wide, src_left=x, src_top=y), 0) for x, y in ((0, 0), (0.25, 0), (-0.25, 0), (0, 0.25), (0, -0.25))]
    assert min(moved) == moved[0], (method, moved)
for fps, want in (("50", 50), ("30000/1001", 30000 / 1001), ("23.976", 24000 / 1001)):
    done = motor.apply(still, "FrameRate", {"fps": fps})
    assert abs(float(done.fps) - want) < 1e-6 and abs(len(done) - 24 * want / 25) < 2, (fps, done.fps, len(done))
one = core.std.BlankClip(format=vs.YUV420P8, width=32, height=32, length=1, color=(90, 120, 140))
dot = lambda **a: tuple(motor.apply(one, "Tweak", a).get_frame(0)[n][5, 5] for n in range(3))
assert (dot(), dot(brightness="10"), dot(saturation="2"), dot(hue="180")) == ((90, 120, 140), (112, 120, 140), (90, 112, 152), (90, 136, 116))

# One number stands for both of a pair, as the sliders write it.
pair = lambda q: motor.apply(noisy, "vsdenoise.deblock_qed", {"quant": q})
assert far(pair("40"), pair("(40, 40)")) == 0 < far(pair("40"), pair("(24, 26)"))

print("ok")
