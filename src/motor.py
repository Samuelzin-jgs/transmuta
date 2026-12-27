"""Helper of Transmuta: describes the filters, builds the filter chain and renders preview frames."""
import enum
import inspect
import json
import re
import sys

import vapoursynth as vs

core = vs.core

SETS = {
    "vsdeinterlace": "Desentrelaçar", "vsdenoise": "Ruído", "vsdehalo": "Halos", "vsdeband": "Faixas e grão",
    "vsaa": "Serrilhado", "vsrgtools": "Nitidez e desfoque", "vsscale": "Escala", "vsmasktools": "Máscaras",
}
SPACES = {
    "Desentrelaçar": "bwdif eedi2 eedi3m eedi3vk2 fieldhint nnedi3vk sneedif znedi3 tivtc vivtc vinverse sangnom interlace iscombed bifrost ftf fb",
    "Ruído": "bm3d bm3dvk bm3dvk2 knlm knlmvk nlm_ispc neo_fft neo_minideen neo_smo neo_vd dfttest2_cpu dctf deen hqdn3d vsfeel zsmooth frfun7 srmdnv mvu mvgpu mv removedirt focus2 smoothuv cdef oxidctf",
    "Nitidez e desfoque": "cas awarp awarpsharpmt warp tcanny tcannyx sharp",
    "Faixas e grão": "grain noise placebo adg",
    "Blocos e artefatos": "deblock pp7 dedot decross dotkill descratch despot dust defreq deflicker rdfl edgefixer bore scd scxvid",
    "Escala": "descale fmtc resize resize2 dpid anime4kcpp rcnv rsnv zit",
    "Cor": "autolevels grwrld retinex timecube vcm lghost",
    "Quadros e legendas": "sub assrender text remap vfrtocfr exblend svp1 svp2",
}
SPACE = {n: c for c, names in SPACES.items() for n in names.split()}
# Not filters: sources, output helpers and functions that only return data.
SKIP_SPACE = {"bs", "ffms2", "lsmas", "d2v", "mpls", "akarin", "cranexpr", "avsinpaint", "mv", "mvu", "mvgpu", "svp1", "composite"}
SKIP_NAME = re.compile(r"(?i)source|version|info|listdevices|output|cache|gpuupload|gpudownload|setvideo|clearframeprops|modifyframe|frameeval|proptoclip|splitplanes|setframeprop|applylog|aggregate|opp2rgb|^lut|get_all_|dmetrics|pre_ss|packrgb|get_field_diff")
ORDER = {"Desentrelaçar": 10, "Blocos e artefatos": 20, "Ruído": 30, "Halos": 40, "Serrilhado": 45, "Escala": 50,
         "Nitidez e desfoque": 60, "Cor": 70, "Faixas e grão": 80, "Quadros e legendas": 90}


def doc_args(doc):
    """Argument texts of a Google-style docstring."""
    out, name = {}, None
    for line in inspect.cleandoc(doc or "").partition("Args:")[2].splitlines():
        if line and not line.startswith(" "):
            break
        m = re.match(r" {4}(\w+): (.*)", line)
        if m:
            name = m[1]
            out[name] = m[2]
        elif name:
            out[name] += "\n" + line.strip()
    return out


def plain_default(v):
    if v is None or v is inspect.Parameter.empty:
        return ""
    if isinstance(v, enum.Enum):
        return v.name
    return repr(v) if isinstance(v, (bool, int, float, str, tuple, list)) else ""


def enum_of(annotation):
    """The first enum named by an annotation, for its list of names."""
    for a in (annotation, *getattr(annotation, "__args__", ())):
        if inspect.isclass(a) and issubclass(a, enum.Enum):
            return a
    return None


def params_of(func):
    """Parameters with real types. One by one: some names exist only for type checkers or inside the class."""
    owner = func.__globals__.get(func.__qualname__.partition(".")[0])
    inside = {n: getattr(owner, n, None) for n in dir(owner)}
    out = []
    for p in inspect.signature(func).parameters.values():
        if isinstance(p.annotation, str):
            try:
                p = p.replace(annotation=eval(p.annotation, func.__globals__, inside))
            except Exception:
                pass
        out.append(p)
    return out


def python_params(func, prefix=""):
    params = params_of(inspect.unwrap(func))
    texts, out = doc_args(func.__doc__), []
    for p in params:
        if p.name in ("self", "clip", "func", "vectors") or p.kind in (p.VAR_KEYWORD, p.VAR_POSITIONAL):
            continue
        e = enum_of(p.annotation)
        out.append({
            "name": prefix + p.name, "tip": texts.get(p.name, ""), "default": plain_default(p.default),
            "type": "bool" if isinstance(p.default, bool) else "enum" if e else "text",
            "values": [m.name for m in e][:60] if e else [], "required": p.default is p.empty,
        })
    return out


def describe():
    out = []
    from vsdeinterlace import QTempGaussMC
    stages = "prefilter analyze denoise basic source_match lossless sharpen back_blend sharpen_limit final motion_blur"
    params = [
        {"name": "fps", "tip": "normal: mesma taxa de quadros. double: um quadro por campo (60i vira 60p).", "default": "normal", "type": "enum", "values": ["normal", "double"], "required": False},
        {"name": "speed", "tip": "fast: busca de movimento e interpolação mais leves. quality: os valores dos autores do filtro, mais lento. O que for mudado abaixo vale sobre os dois.", "default": "fast", "type": "enum", "values": ["fast", "quality"], "required": False},
    ]
    for s in stages.split():
        params += python_params(getattr(QTempGaussMC, s), s + "__")
    out.append({"key": "QTGMC", "tab": "Desentrelaçar", "tip": inspect.cleandoc(QTempGaussMC.__doc__ or ""), "params": params})
    for module, tab in SETS.items():
        m = __import__(module)
        for name in sorted(getattr(m, "__all__", None) or dir(m)):
            f = getattr(m, name, None)
            if not inspect.isfunction(f) or not f.__module__.startswith(module) or name.startswith("_") or SKIP_NAME.search(name):
                continue
            first = next(iter(inspect.signature(f).parameters), "")
            if first not in ("clip", "bobbed", "src"):
                continue
            params = python_params(f)
            # A second required clip or a callable cannot be typed into a field.
            if any(p["required"] for p in params):
                continue
            out.append({"key": f"{module}.{name}", "tab": tab, "tip": inspect.cleandoc(f.__doc__ or "").partition("Args:")[0].strip(), "params": params})
    for plugin in core.plugins():
        if plugin.namespace in SKIP_SPACE:
            continue
        for f in plugin.functions():
            args = [a.split(":") for a in f.signature.split(";") if ":" in a]
            nodes = [a for a in args if a[1].startswith("vnode") and "opt" not in a]
            if SKIP_NAME.search(f.name) or len(nodes) != 1 or args[0] is not nodes[0] or not f.return_signature.startswith("clip:vnode"):
                continue
            params = [{"name": a[0], "tip": f"Tipo: {a[1]}" + ("" if "opt" in a else " (obrigatório)"), "default": "", "type": "text", "values": [], "required": "opt" not in a}
                      for a in args[1:] if a[1].rstrip("[]") in ("int", "float", "data")]
            if any(a[1].rstrip("[]") not in ("int", "float", "data") and "opt" not in a for a in args[1:]):
                continue
            out.append({"key": f"{plugin.namespace}.{f.name}", "tab": SPACE.get(plugin.namespace, "Outros"), "tip": f"{plugin.name}\n{f.signature}", "params": params})
    for f in out:
        f["order"] = ORDER.get(f["tab"], 65)
    return out


def value(s):
    """Text of a field as Python data: 3, 1.5, true, [1,2], or plain text."""
    low = s.strip().lower()
    if low in ("true", "false"):
        return low == "true"
    try:
        return json.loads(s.replace("(", "[").replace(")", "]"))
    except ValueError:
        parts = [p.strip() for p in s.split(",")]
        try:
            return [json.loads(p) for p in parts] if len(parts) > 1 else s
        except ValueError:
            return s


def convert(clip, fmt):
    if clip.format.id == fmt:
        return clip
    f, args = core.get_video_format(fmt), {}
    if f.color_family == vs.YUV and clip.format.color_family == vs.RGB:
        args["matrix"] = MATRIX
    elif clip.format.color_family == vs.YUV and f.color_family == vs.RGB:
        args["matrix_in"] = MATRIX
    return core.resize.Bicubic(clip, format=fmt, **args)


MATRIX = 1


def plain_expr(expr):
    """Rewrites an akarin expression for std.Expr, the one that runs on the GPU. KeyError if it has no equivalent there."""
    count = {"sqrt": 1, "abs": 1, "exp": 1, "log": 1, "not": 1, "?": 3} | dict.fromkeys("+ - * / max min pow > < = >= <= and or xor".split(), 2)
    names = "xyzabcdefghijklmnopqrstuvw"
    stack, saved = [], {}
    for word in expr.split():
        if re.fullmatch(r"[a-z]|-?[\d.]+(e-?\d+)?", word):
            stack.append(word)
        elif m := re.fullmatch(r"src(\d+)", word):
            stack.append(names[int(m[1])])
        elif m := re.fullmatch(r"dup(\d*)", word):
            stack.append(stack[-1 - int(m[1] or 0)])
        elif m := re.fullmatch(r"swap(\d*)", word):
            n = -1 - int(m[1] or 1)
            stack[-1], stack[n] = stack[n], stack[-1]
        elif m := re.fullmatch(r"(\w+)([!@])", word):
            if m[2] == "!":
                saved[m[1]] = stack.pop()
            else:
                stack.append(saved[m[1]])
        elif word == "clamp":
            x, low, high = stack[-3:]
            stack[-3:] = [f"{x} {low} max {high} min"]
        else:
            n = count[word]
            stack[-n:] = [" ".join([*stack[-n:], word])]
    result, = stack
    return result


class GpuPlugin:
    """A plugin whose results go back to the GPU, for the few steps that exist only for the CPU."""
    def __init__(self, plugin):
        self.plugin = plugin

    def __getattr__(self, name):
        def run(*args, **kwargs):
            if self.plugin.namespace == "akarin" and name == "Expr":
                clips, expr, *rest = args
                try:
                    plain = [plain_expr(e) for e in ([expr] if isinstance(expr, str) else expr)]
                    return core.std.Expr(clips, plain, *rest[:1])
                except (KeyError, IndexError, ValueError, vs.Error):
                    pass
            return core.std.GPUUpload(getattr(self.plugin, name)(*args, **kwargs))
        return run


class GpuCore:
    def __getattr__(self, name):
        # The GPU version of the motion search has the same functions as the CPU one.
        found = getattr(core, "mvgpu" if name == "mvu" else name)
        both = ("std", "resize", "mvu", "vsfeel")
        return GpuPlugin(found) if isinstance(found, vs.Plugin) and name not in both else found


def qtgmc_on_gpu(clip, args, fps):
    """Keeps the frames on the GPU: each trip to the CPU costs more than the filters themselves.

    The library's own functions are replaced only while the chain is built, so other filters are not affected.
    """
    from contextlib import ExitStack
    from unittest.mock import patch
    import vsdeinterlace.qtgmc as jet
    from vsaa import NNEDI3
    from vskernels import Catrom

    # Scene cuts come from the fields before they go to the GPU, or the CPU would wait for it at every frame.
    fields = core.std.SeparateFields(clip)
    stats = core.std.PlaneStats(fields[0] + fields[:-1], fields)

    def scenes(c, threshold=0.1):
        cuts = core.akarin.PropExpr([stats, stats[1:]], lambda: {
            "_SceneChangePrev": f"x.PlaneStatsDiff {threshold} > 1 0 ?",
            "_SceneChangeNext": f"y.PlaneStatsDiff {threshold} > 1 0 ?",
        })
        return core.std.CopyFrameProps(c, cuts, props=["_SceneChangePrev", "_SceneChangeNext"])

    before = clip.format
    clip = core.std.GPUUpload(clip)
    # Without a limit it fills the card. Below about 2 GB for SD it gets a third slower; larger frames need more.
    core.max_vram_cache_size = min(core.max_vram_cache_size, max(2500, 2500 * clip.width * clip.height // (720 * 576)))
    if before.bits_per_sample < 16:
        # The GPU's NNEDI3 and blur take no less than 16 bits.
        deep = core.query_video_format(before.color_family, vs.INTEGER, 16, before.subsampling_w, before.subsampling_h)
        clip = core.std.Expr(clip, f"x {1 << 16 - before.bits_per_sample} *", deep.id)
    # The author's own choice needs a Python package that is not in the runtime.
    args.setdefault("denoise__func", lambda c, tr=1: core.vsfeel.DFTTest(c, sigma=8, tbsize=2 * tr + 1))
    with ExitStack() as undo:
        for module in ("vsdenoise.mvtools.mvtools", "vsexprtools.funcs", "vsdeband.noise"):
            undo.enter_context(patch.object(sys.modules[module], "core", GpuCore()))
        for mode in (jet.repair.Mode, jet.remove_grain.Mode):
            on_cpu = mode.__call__
            undo.enter_context(patch.object(mode, "__call__", lambda *a, f=on_cpu: core.std.GPUUpload(f(*a))))
        median = jet.median_blur
        undo.enter_context(patch.object(jet, "median_blur", lambda *a, **k: core.std.GPUUpload(median(*a, **k))))
        undo.enter_context(patch.object(jet, "sc_detect", scenes))
        undo.enter_context(patch.object(jet, "gauss_blur", lambda c, sigma: core.vsfeel.GaussBlur(c, sigma)))
        undo.enter_context(patch.object(Catrom, "bob_function", core.resize.Bob))
        undo.enter_context(patch.object(NNEDI3, "_deinterlacer_function", property(lambda self: core.vsfeel.NNEDI3)))
        done = run_qtgmc(clip, args, fps)
    return done if done.format.id == before.id else core.resize.Point(done, format=before.id)


def run_qtgmc(clip, args, fps):
    from vsdeinterlace import QTempGaussMC
    return QTempGaussMC(**args).bob(clip) if fps == "double" else QTempGaussMC(**args).deinterlace(clip)[::2]


def qtgmc(clip, gpu=False, fps="normal", speed="fast", **args):
    from vsaa import NNEDI3
    if speed == "fast":
        args = {"basic__tr": 1, "analyze__refine": 0, "basic__bobber": NNEDI3(nsize=1, nns=1, qual=1)} | args
    args.setdefault("basic__bobber", NNEDI3(nsize=1))
    return qtgmc_on_gpu(clip, args, fps) if gpu else run_qtgmc(clip, args, fps)


def enums(func, args):
    """Names of enum members become members."""
    for p in params_of(inspect.unwrap(func)):
        e = enum_of(p.annotation)
        if e and isinstance(args.get(p.name), str) and args[p.name] in e.__members__:
            args[p.name] = e[args[p.name]]


def call(key, clip, args, gpu):
    if key == "QTGMC":
        from vsdeinterlace import QTempGaussMC
        for stage in {n.partition("__")[0] for n in args if "__" in n}:
            part = {n.partition("__")[2]: v for n, v in args.items() if n.startswith(stage + "__")}
            enums(getattr(QTempGaussMC, stage), part)
            args.update({f"{stage}__{n}": v for n, v in part.items()})
        return qtgmc(clip, gpu, **args)
    space, name = key.split(".")
    if space in SETS:
        f = getattr(__import__(space), name)
        enums(f, args)
        return f(clip, **args)
    return getattr(getattr(core, space), name)(clip, **args)


def apply(clip, key, args, only="", merge=100, region="", gpu=False):
    """Runs one filter. Filters accept few pixel formats, so others are tried and the result converted back."""
    before, args = clip, {k: value(v) for k, v in args.items()}
    x = y = w = h = 0
    if region:
        x, y, w, h = (int(n) for n in region.split(","))
        clip = core.std.CropAbs(clip, w, h, x, y)
    f, errors, done = clip.format, {}, None
    yuv = [(vs.INTEGER, 16), (vs.FLOAT, 32), (vs.INTEGER, 8)]
    formats = [f.id]
    if f.color_family != vs.GRAY:
        formats += [core.query_video_format(f.color_family, t, b, f.subsampling_w, f.subsampling_h).id for t, b in yuv]
        formats += [vs.YUV444P16, vs.YUV444PS, vs.YUV420P16, vs.YUV420P8, vs.RGBS, vs.RGB48, vs.RGB24]
    for fmt in dict.fromkeys(formats):
        try:
            done = call(key, convert(clip, fmt), dict(args), gpu)
            break
        except Exception as e:
            errors[str(e).removeprefix(f"{key.partition('.')[2]}: ")] = None
    if done is None:
        raise RuntimeError(f"{key}: " + " | ".join(list(errors)[:3]))
    done = core.std.GPUDownload(done)
    if done.format.id != f.id:
        done = convert(done, f.id)
    same = (done.width, done.height, done.num_frames) == (clip.width, clip.height, clip.num_frames)
    if (region or merge < 100 or only) and not same:
        raise RuntimeError(f"{key}: região, mesclagem e trecho só servem para filtros que mantêm tamanho e número de quadros")
    if merge < 100:
        done = core.std.Merge(clip, done, merge / 100)
    if region:
        full = [core.std.AddBorders(c, x, before.width - x - w, y, before.height - y - h) for c in
                (done, core.std.BlankClip(done, format=f.replace(color_family=vs.GRAY, subsampling_w=0, subsampling_h=0).id, color=(1 << f.bits_per_sample) - 1 if f.sample_type == vs.INTEGER else 1.0))]
        done = core.std.MaskedMerge(before, full[0], full[1], first_plane=True)
    if only:
        a, _, b = only.partition("-")
        a, b = int(a), int(b or a) + 1
        done = before[:a] + done[a:b] + before[b:] if a else done[:b] + before[b:]
    return done


def keep(clip, cuts):
    """Only the given frame ranges: "0-99; 500-800"."""
    parts = [p.partition("-") for p in cuts.split(";") if p.strip()]
    return core.std.Splice([clip[int(a):int(b) + 1] for a, _, b in parts])


def main():
    mode = sys.argv[1]
    if mode == "describe":
        print(json.dumps(describe()))
        return
    exec(compile(open(sys.argv[2], encoding="utf-8").read(), sys.argv[2], "exec"), {"__name__": "__vapoursynth__"})
    out = vs.get_output(0).clip
    if mode == "info":
        print(json.dumps({"frames": out.num_frames, "width": out.width, "height": out.height, "fps": [out.fps.numerator, out.fps.denominator], "format": out.format.name}))
        return
    source, n = vs.get_output(1).clip, int(sys.argv[3])
    for which, clip, at in (("before", source, n), ("after", out, n * out.num_frames // source.num_frames)):
        f = convert(clip[min(at, clip.num_frames - 1)], vs.RGB24).get_frame(0)
        import numpy
        pixels = numpy.dstack([numpy.asarray(f[p]) for p in range(3)])
        with open(f"{sys.argv[4]}/{which}.ppm", "wb") as o:
            o.write(b"P6 %d %d 255\n" % (f.width, f.height) + pixels.tobytes())


if __name__ == "__main__":
    main()
