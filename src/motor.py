"""Helper of Transmuta: describes the filters, builds the filter chain and renders preview frames."""
import functools
import enum
import inspect
import json
import math
import re
import os
import sys
import threading
from collections import Counter

os.environ.setdefault("MVK_CONFIG_LOG_LEVEL", "1")  # On macOS: errors only, not a page about the card.
import vapoursynth as vs

core = vs.core

SETS = {
    "vsdeinterlace": "Deinterlacing", "vsdenoise": "Noise", "vsdehalo": "Halos", "vsdeband": "Banding and grain",
    "vsaa": "Aliasing", "vsrgtools": "Sharpening and blur", "vsscale": "Scaling", "vsmasktools": "Masks",
}
SPACES = {
    "Deinterlacing": "bwdif eedi2 eedi3m eedi3vk2 fieldhint nnedi3vk sneedif znedi3 tivtc vivtc vinverse sangnom interlace iscombed bifrost ftf",
    "Noise": "bm3d bm3dvk bm3dvk2 knlm knlmvk nlm_ispc neo_fft neo_minideen neo_smo neo_vd dfttest2_cpu dctf deen hqdn3d vsfeel zsmooth frfun7 srmdnv mvu mvgpu mv removedirt focus2 smoothuv cdef oxidctf",
    "Sharpening and blur": "cas awarp awarpsharpmt warp tcanny tcannyx sharp",
    "Banding and grain": "grain noise placebo adg",
    "Blocks and artefacts": "deblock pp7 dedot decross dotkill descratch despot dust defreq deflicker rdfl edgefixer bore fb scd scxvid",
    "Scaling": "descale fmtc resize resize2 dpid anime4kcpp rcnv rsnv zit",
    "Colour": "autolevels grwrld retinex timecube vcm lghost",
    "Frames and subtitles": "sub assrender text remap vfrtocfr exblend svp1 svp2",
}
SPACE = {n: c for c, names in SPACES.items() for n in names.split()}
# Not filters: sources, output helpers and functions that only return data.
SKIP_SPACE = {"bs", "ffms2", "lsmas", "d2v", "mpls", "akarin", "cranexpr", "avsinpaint", "mv", "mvu", "mvgpu", "svp1", "composite"}
SKIP_NAME = re.compile(r"(?i)source|version|info|listdevices|output|cache|gpuupload|gpudownload|setvideo|clearframeprops|modifyframe|frameeval|proptoclip|splitplanes|setframeprop|applylog|aggregate|opp2rgb|^lut|get_all_|dmetrics|pre_ss|packrgb|get_field_diff")
ORDER = {"Deinterlacing": 10, "Blocks and artefacts": 20, "Noise": 30, "Halos": 40, "Aliasing": 45, "Scaling": 50,
         "Sharpening and blur": 60, "Colour": 70, "Banding and grain": 80, "Frames and subtitles": 90}


# Names that say what the filter does, where the plugin's own name does not.
TITLES = dict(line.split(": ", 1) for line in """
YCDelay: Y/C delay (chroma shift)
SMDegrain: Motion-compensated denoise and sharpen (SMDegrain)
SpotLess: Remove dust and spots (SpotLess)
Stabilize: Stabilize a shaky picture
Antialias: Antialiasing (daa, santiag)
FrameRate: Smooth frame rate conversion
Tweak: Brightness, contrast, colour (Tweak)
QTGMC: QTGMC deinterlacer
vsdeinterlace.deblend: Deblend
vsdeinterlace.sivtc: Simple inverse telecine (SIVTC)
vsdeinterlace.vdecimate: Drop duplicate frames (VDecimate)
vsdeinterlace.vfm: Field matching (VFM)
vsdeinterlace.vinverse: Remove residual combing (Vinverse)
vsdeinterlace.weave: Weave fields
vsdenoise.ccd: Chroma denoise (CCD)
vsdenoise.deblock_qed: Deblock QED
vsdenoise.mc_degrain: Motion-compensated denoise (MCDegrain)
vsdenoise.mpeg2stinx: MPEG-2 chroma fix (mpeg2stinx)
vsdenoise.wnnm: WNNM denoise
vsdehalo.YAHR: Halo remover (YAHR)
vsdehalo.hq_dering: HQ dering
vsdeband.mdb_bilateral: Bilateral deband (mdb)
vsdeband.pfdeband: Prefiltered deband
vsdeband.placebo_deband: Deband (libplacebo)
vsdehalo.fine_dehalo2: Fine dehalo 2
vcm.DeJitter: Remove jitter
vszip.ColorMap: Colour map
std.Prewitt: Edge mask: Prewitt (std)
std.Sobel: Edge mask: Sobel (std)
resize.Bob: Bob deinterlacer
resize2.Bob: Bob deinterlacer
vsaa.pre_aa: Pre-antialiasing
vsrgtools.awarpsharp: Warp sharpen (AWarpSharp)
vsrgtools.sbr: SBR (soften without ringing)
vsmasktools.adg_mask: Adaptive grain mask
vsmasktools.limited_linemask: Limited line mask
vsmasktools.retinex: Retinex (vs-jetpack)
cdef.CDEF: AV1 directional enhancement (CDEF)
sub.ImageFile: Burn image subtitles from a file
sub.Subtitle: Write text over the video
sub.TextFile: Burn text subtitles from a file
remap.RemapFramesSimple: Remap frames (simple)
remap.Remf: Remap frames (Remf)
remap.Remfs: Remap frames (Remfs)
vfrtocfr.VFRToCFR: Variable to constant frame rate
focus2.TemporalSoften2: Temporal soften 2
scd.Detect: Scene change detection (SCD)
knlm.KNLMeansCL: Non-local means denoise (KNLMeansCL)
knlmvk.KNLMeans: Non-local means denoise (KNLMeans)
zsmooth.TTempSmooth: Temporal smooth (TTempSmooth)
neo_smo.TTempSmooth: Temporal smooth (TTempSmooth)
zsmooth.CCD: Chroma denoise (CCD)
neo_smo.CCD: Chroma denoise (CCD)
zsmooth.Cnr4: Chroma noise reduction (Cnr4)
neo_smo.Cnr4: Chroma noise reduction (Cnr4)
neo_smo.F3kdb: Deband (f3kdb)
neo_smo.MiniDeen: MiniDeen denoise
neo_minideen.MiniDeen: MiniDeen denoise
neo_smo.Deen: Deen denoise
deen.Deen: Deen denoise
ftf.FixFades: Fix telecined fades
vinverse.vinverse: Remove residual combing (Vinverse)
vinverse.vinverse2: Remove residual combing (Vinverse 2)
grain.Add: Add film grain (AddGrain)
noise.Add: Add noise (vs-noise)
adg.Mask: Adaptive grain mask
bwdif.Bwdif: Bwdif deinterlacer
cas.CAS: Contrast adaptive sharpen (CAS)
dctf.DCTFilter: DCT frequency filter
zsmooth.DCTFilter: DCT frequency filter
neo_smo.DCTFilter: DCT frequency filter
oxidctf.DCTFilter: DCT frequency filter
eedi2.EEDI2: EEDI2 field interpolation
eedi3m.EEDI3: EEDI3 field interpolation
eedi3vk2.EEDI3: EEDI3 field interpolation
vszip.EEDI3: EEDI3 field interpolation
vszipcl.EEDI3: EEDI3 field interpolation
vszipcu.EEDI3: EEDI3 field interpolation
vsfeel.EEDI3: EEDI3 field interpolation
vszip.EEDI3H: EEDI3 column interpolation
vszipcl.EEDI3H: EEDI3 column interpolation
vszipcu.EEDI3H: EEDI3 column interpolation
vsfeel.EEDI3H: EEDI3 column interpolation
vsfeel.EEDI3AA: EEDI3 antialiasing
nnedi3vk.NNEDI3: NNEDI3 field interpolation
vszipcu.NNEDI3: NNEDI3 field interpolation
vsfeel.NNEDI3: NNEDI3 field interpolation
sneedif.NNEDI3: NNEDI3 field interpolation
znedi3.nnedi3: NNEDI3 field interpolation
iscombed.IsCombed: Combed frame detection
lghost.LGhost: Ghost reduction (LGhost)
pp7.DeblockPP7: Deblock (PP7)
sangnom.SangNom: SangNom antialiasing
interlace.Interlace: Interlace progressive video
tcanny.TCanny: Canny edge mask (TCanny)
tcannyx.TCanny: Canny edge mask (TCanny)
vszip.CLAHE: Adaptive contrast (CLAHE)
vszip.Checkmate: Dot crawl remover (Checkmate)
vszip.CombMaskMT: Comb mask (MT)
vszip.MosquitoNR: Mosquito noise reduction
vszip.NLMeans: Non-local means denoise (NLMeans)
vszipcl.NLMeans: Non-local means denoise (NLMeans)
vszipcu.NLMeans: Non-local means denoise (NLMeans)
vsfeel.NLMeans: Non-local means denoise (NLMeans)
nlm_ispc.NLMeans: Non-local means denoise (NLMeans)
vszip.WNNM: WNNM denoise
vsfeel.WNNM: WNNM denoise
vszip.BM3D: BM3D denoise
vszipcu.BM3D: BM3D denoise
bm3dvk.BM3D: BM3D denoise
bm3dvk2.BM3D: BM3D denoise
vsfeel.BM3D: BM3D denoise
vszipcu.BM3Dv2: BM3D v2 denoise
bm3dvk.BM3Dv2: BM3D v2 denoise
vsfeel.BM3Dv2: BM3D v2 denoise
bm3d.Basic: BM3D basic estimate
bm3d.VBasic: V-BM3D basic estimate
bm3d.RGB2OPP: RGB to opponent colours (BM3D)
vszipcu.DFTTest: DFTTest denoise
vsfeel.DFTTest: DFTTest denoise
dfttest2_cpu.DFTTest: DFTTest denoise
neo_fft.DFTTest: DFTTest denoise
neo_fft.FFT3D: FFT3D denoise
vszipcu.FGrain: Film grain (FGrain)
vszipcl.GaussBlur: Gaussian blur
vszipcu.GaussBlur: Gaussian blur
vsfeel.GaussBlur: Gaussian blur
vsfeel.Box: Box blur
warp.ABlur: Warp blur mask (ABlur)
warp.ASobel: Warp edge mask (ASobel)
warp.AWarpSharp2: Warp sharpen (AWarpSharp2)
awarpsharpmt.aBlur: Warp blur mask (aBlur)
awarpsharpmt.aSobel: Warp edge mask (aSobel)
awarpsharpmt.aWarpSharp: Warp sharpen (aWarpSharp)
awarpsharpmt.aWarpSharp2: Warp sharpen (aWarpSharp2)
bifrost.Bifrost: Rainbow remover (Bifrost)
bifrost.BlockDiff: Block difference (Bifrost)
decross.DeCross: Rainbow remover (DeCross)
dedot.Dedot: Dot crawl and rainbow remover (Dedot)
dotkill.DotKillS: Dot crawl remover, spatial (DotKillS)
dotkill.DotKillT: Dot crawl remover, temporal (DotKillT)
dotkill.DotKillZ: Dot crawl remover, static (DotKillZ)
smoothuv.SmoothUV: Rainbow remover (SmoothUV)
frfun7.Frfun7: Frfun7 denoise
hqdn3d.Hqdn3d: HQDN3D denoise
srmdnv.SRMD: AI upscale (SRMD)
rcnv.RealCUGAN: AI upscale (RealCUGAN)
rsnv.RealSR: AI upscale (RealSR)
anime4kcpp.ACUpscale: AI upscale for anime (Anime4K)
neo_vd.VagueDenoiser: Wavelet denoise (VagueDenoiser)
scxvid.Scxvid: Scene change detection (Xvid)
tivtc.TDecimate: Drop duplicate frames (TDecimate)
tivtc.TFM: Field matching (TFM)
vivtc.VDecimate: Drop duplicate frames (VDecimate)
vivtc.VFM: Field matching (VFM)
zit.IT: Inverse telecine (IT)
assrender.FrameProp: Render subtitles from frame data (AssRender)
assrender.Subtitle: Write text over the video (AssRender)
assrender.TextSub: Burn ASS or SRT file (AssRender)
svp2.SmoothFps_NVOF: Frame interpolation, NVIDIA optical flow (SVP)
descratch.DeScratch: Remove film scratches (DeScratch)
grwrld.grayworld: White balance (Gray world)
retinex.MSRCP: Retinex, chromaticity preserved (MSRCP)
retinex.MSRCR: Retinex, colour restoration (MSRCR)
std.AssumeFPS: Assume frame rate
std.CropAbs: Crop to size
std.CropRel: Crop by borders
std.Expr: Pixel expression
std.PEMVerifier: Pixel range check
std.Turn180: Rotate 180°
std.Turn270: Rotate 270°
std.Turn90: Rotate 90°
text.FrameNum: Show frame number
text.FrameProps: Show frame properties
text.Text: Show text
placebo.Shader: GLSL shader
dpid.Dpid: Detail-preserving downscale (Dpid)
timecube.Cube: 3D LUT (timecube)
fmtc.bitdepth: Bit depth conversion
fmtc.histluma: Luma histogram stretch
fmtc.matrix: Colour matrix conversion
fmtc.matrix2020cl: BT.2020 constant luminance conversion
fmtc.nativetostack16: Native to stacked 16 bits
fmtc.stack16tonative: Stacked to native 16 bits
fmtc.primaries: Colour primaries conversion
fmtc.transfer: Transfer curve conversion
vcm.Amp: Amplify detail
vcm.DeBarrel: Correct barrel distortion
vcm.F1QClean: Row frequency cleaner
vcm.F1QLimit: Row frequency limiter
vcm.F1Quiver: Row frequency filter
vcm.F2QBlur: 2D frequency blur
vcm.F2QLimit: 2D frequency limiter
vcm.F2QSharp: 2D frequency sharpen
vcm.F2Quiver: 2D frequency filter
vcm.Fisheye: Fisheye correction
vcm.GBlur: Gaussian blur
vcm.MBlur: Motion blur
vcm.Hist: Histogram adjustment
vcm.Neural: Neural network filter
vcm.SaltPepper: Salt and pepper noise remover
autolevels.AutoGamma: Automatic gamma
autolevels.AutoLevels: Automatic levels
defreq.DeFreq: Remove a frequency pattern (DeFreq)
despot.DeSpot: Remove dust and spots (DeSpot)
exblend.AnimDeblend: Deblend animation
exblend.ExBlend: Replace blended frames (ExBlend)
exblend.Scan: Find blended frames (ExBlend)
bore.MultiPlane: Fix dirty borders, all planes
bore.SinglePlane: Fix dirty borders, one plane
bore.SinglePlaneDebug: Fix dirty borders, one plane (debug)
bore.SinglePlaneLimited: Fix dirty borders, one plane (limited)
bore.SinglePlaneWeighted: Fix dirty borders, one plane (weighted)
edgefixer.Continuity: Fix dirty borders (EdgeFixer)
""".strip().splitlines())


def title(key):
    """A readable name: from the list above, or the function's own name in words, as "box_blur" or "RemoveGrain"."""
    space, _, name = key.rpartition(".")
    words = re.sub(r"(?<=[a-z])(?=[A-Z])", " ", name.replace("_", " ")).split()
    # Abbreviations stay as they are.
    words = [w if len(w) == 1 or w[1:] != w[1:].lower() else w.lower() for w in words]
    text = TITLES.get(key) or " ".join(words)
    text = text[0].upper() + text[1:]
    if space == "edgemasks":
        return f"Edge mask: {name}"
    if space in ("resize", "resize2"):
        return TITLES.get(key) or f"Resize: {name}"
    if space == "descale":
        # This plugin has both ways: Debicubic undoes Bicubic.
        return f"Descale: {name[2:].capitalize()}" if name.startswith("De") else f"Upscale: {name}"
    return text


def name_filters(filters):
    """Gives each a title of its own. Where several plugins do the same, the plugin's name tells them apart."""
    count = Counter(title(f["key"]).lower() for f in filters)
    for f in filters:
        f["title"] = title(f["key"])
        if count[f["title"].lower()] > 1:
            f["title"] += f" · {f['key'].partition('.')[0]}"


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


def limits():
    """What limits.txt knows: per filter, and per function name, since several plugins offer the same function."""
    out = {}
    for line in open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "limits.txt"), encoding="utf-8"):
        key, *params = line.split()
        if key == "#":
            continue
        known = {}
        for p in params:
            name, v = p.split("=")
            known[name] = [json.loads(n) if n else None for n in (v.split("|") if "|" in v else v.split(".."))], "|" in v
        out[key] = known
        for name, v in known.items():
            out.setdefault(key.partition(".")[2].lower(), {}).setdefault(name, v)
    return out


def explain(filters):
    """Gives every parameter the plain name and the explanation of explain.txt: that of the function, or else of the name."""
    known = {}
    for line in open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "explain.txt"), encoding="utf-8"):
        if not line.startswith("#"):
            name, _, text = line.strip().partition(": ")
            known[name.lower() if "." in name else name] = text.split(" | ")
    for f in filters:
        function = f["key"].rpartition(".")[2].lower()
        for p in f["params"]:
            name = p["name"]
            found = known.get(f"{function}.{name}".lower()) or known.get(name) or known.get(name.rpartition("__")[2])
            doc = re.sub(r"^Type: \S+\s*", "", p["tip"])
            p["label"], p["tip"] = (found[0], f"{found[1]}\n{doc}".strip()) if found else (name[:1].upper() + name[1:].replace("__", ": ").replace("_", " "), doc)


ON_OFF = re.compile(r"""(?x)chroma|scalep|hp|prefer_props|fulls?|fulld|tffd?|use_shared_memory|zmean|ucubic|cost3|show|constant|autogamma|autolevel|norow|d[hw]
    |residual|adaptive_aggregation|zero_init|fast_fused|info|approximate_gamma|chromatic_adaptation|dyn|staticnoise|corplane|expand|mt|transpose_first
    |int16_\w+|exp|show_\w+|conservative_mask|aggressive|fitluma|fullscan|decimate|use_\w+|segmenthor|segmentvert|original|blur_first|dynamic_grain
    |keep_tv_range|unghost|borderfix|dryrun|mChroma|mchroma|tv_range|sceneref|force(_\w+)?|interlacedd?|display|denoise|noblend|ssd|exPP|tcfv1|motpn|mark
    |modify_duration|extend|inverse_tone_mapping|gamut_expansion|dynamic_peak_detection|debug|scale|luma|stabilize|mask_first_plane|metric|contra""")
# Upper ends for what has none: they only say how far the slider goes, any number can be typed.
GUESS = [(re.compile(p), r) for p, r in (
    (r"src_(left|top)", (-50, 50)), (r"left|right|top|bottom|border_\w", (0, 400)), (r"(src_|frame_)?(width|height)|w|h", (0, 4096)), (r"src_m(ax|in)", (0, 10000)),
    (r"[xy]", (0, 1000)), (r"[sd]ar", (0.5, 3)), (r"fps", (1, 240)), (r"min|max|m(in|ax)_(in|out)|v[01]|sense", (0, 255)), (r"mdiff", (0, 20)), (r"\w+_damping", (3, 6)),
    (r"fps\w+|format|frames?|first|last|\w*lap_?\w*file|total\w*|lut3d_size", None),
    (r"device\w*|gpu_id", (0, 3)), (r"num_streams|gpu_thread", (1, 8)), (r"\w*threads|ncpu", (0, 32)),
    (r"opt", (0, 4)), (r"range(_in)?", (0, 1)), (r"noise_restore", (0, 1)), (r"mode", (0, 24)), (r"seed", (0, 1000)),
    (r"thscd1", (0, 400)), (r"thscd2", (0, 100)), (r"thsad\w*", (0, 1500)), (r"tr", (0, 6)),
    (r"[hv]?rad(ius)?\w*|\w+_radius|filterRadius|mrad", (0, 16)), (r"[hv]?passes|iterations|refine", (0, 8)),
    (r"block_?size|blksize|block_?[xy]|block", (4, 64)), (r"overlap", (0, 32)), (r"sigma\w*", (0, 20)), (r"blur\w*", (0, 4)),
    (r"th(r|resh|reshold|[YUVCm12_]).*|t[a-z]?th.*|\w+_?thr(esh(old)?)?", (0, 255)), (r"\w*str(ength)?|sharp\w*|contra_str", (0, 10)),
    (r"alpha|beta|similarity|bias|merge_factor", (0, 1)), (r"gamma|gcor", (0, 5)), (r"filter_param_\w+", (-1, 8)), (r"nominal_luminance", (0, 1000)),
    (r"[ab]offset", (-51, 51)), (r"\w*var|grain", (0, 20)), (r"sx|sy", (-10, 10)),
)]


QTGMC_RANGE = {
    "prefilter__sc_threshold": (0, 1), "prefilter__limit": (0, 20), "prefilter__strength": (0, 5), "analyze__force_tr": (0, 6), "denoise__tr": (0, 6), "sharpen__strength": (0, 2),
    "sharpen__offset": (0, 2), "sharpen__thin": (0, 1), "back_blend__scale": (0, 8), "sharpen_limit__radius": (0, 5), "sharpen_limit__clamp": (0, 20),
    "motion_blur__fps_divisor": (1, 8),
}


# What a name alone does not tell. A pair of numbers takes one number for both.
OWN_RANGE = {
    "vsdenoise.deblock_qed": {"quant": [0, 60, 1], "alpha": [-20, 20, 1], "beta": [-20, 20, 1]}, "vsdeinterlace.vfm": {"y": [0, 100, 1]}, "neo_smo.F3kdb": {"y": [0, 64, 0.5]},
    "neo_smo.DegrainMedian": {"limit": [0, 50, 0.5]}, "zsmooth.DegrainMedian": {"limit": [0, 50, 0.5]},
    "lghost.LGhost": {"shift": [-100, 100, 1], "intensity": [-127, 127, 1]},
}


def named(e, prefix):
    return [f"{m.value} = {m.name.lower().removeprefix(prefix).replace('_', ' ')}" for m in e if m.value >= 0]


def choices():
    """Values to pick by name. Text before " = " is the value."""
    out = {
        "planes": ["0 = luma", "1,2 = chroma", "0,1,2 = all", "1 = U", "2 = V"],
        "nsize": ["0 = 8x6", "1 = 16x6", "2 = 32x6", "3 = 48x6", "4 = 8x4", "5 = 16x4", "6 = 32x4"],
        "nns": ["0 = 16 neurons", "1 = 32 neurons", "2 = 64 neurons", "3 = 128 neurons", "4 = 256 neurons"],
        "qual": ["1 = fast", "2 = better"],
        "etype": ["0 = absolute error", "1 = squared error"],
        "matrix_s": "709 470bg 170m 2020ncl 2020cl 240m fcc ycgco ictcp rgb unspec".split(),
        "transfer_s": "709 601 470m 470bg 240m linear log100 log316 st2084 std-b67 srgb xvycc 2020_10 2020_12 unspec".split(),
        "primaries_s": "709 170m 470m 470bg 240m film 2020 st428 st431-2 st432-1 jedec-p22 unspec".split(),
        "range_s": ["limited", "full"],
        "chromaloc_s": "left center top_left top bottom_left bottom".split(),
        "dither_type": "none ordered random error_diffusion".split(),
        "filter": "point bilinear bicubic spline16 spline36 spline64 lanczos".split(),
        "resample_filter_uv": "point bilinear bicubic spline16 spline36 spline64 lanczos".split(),
        "matrix": named(vs.MatrixCoefficients, "matrix_"),
        "transfer": named(vs.TransferCharacteristics, "transfer_"),
        "primaries": named(vs.ColorPrimaries, "primaries_"),
        "chromaloc": named(vs.ChromaLocation, "chroma_"),
        "blksize": ["8", "16", "32", "64"],
        "blockx": ["4", "8", "16", "32", "64"],
        "blocky": ["4", "8", "16", "32", "64"],
        "channels": ["auto", "YUV", "Y", "UV", "RGB"],
        "profile": ["fast", "lc = low complexity", "np = normal", "high", "vn = very noisy"],
    }
    for n in ("matrix", "transfer", "primaries", "chromaloc"):
        out[n + "_in"], out[n + "_in_s"] = out[n], out[n + "_s"]
    return out | {"range_in_s": out["range_s"]}


def friendly(filters):
    """Gives text parameters a list to pick from ("values") or a slider ("range": from, to, step) where that makes sense."""
    known, picks = limits(), choices()
    for f in filters:
        plugin = f["key"] != "QTGMC" and f["key"].partition(".")[0] not in SETS
        # A twin of another plugin mostly takes the same values.
        table = known.get(f["key"].partition(".")[2].lower(), {}) | known.get(f["key"], {}) if plugin else {}
        for p in f["params"]:
            of, name = p.pop("of", ""), p["name"].rpartition("__")[2]
            if p["type"] != "text":
                continue
            if name in OWN_RANGE.get(f["key"], {}):
                p["range"] = OWN_RANGE[f["key"]][name]
                continue
            ends, listed = table.get(name, ([None, None], False))
            array, of = of.endswith("[]"), of.removesuffix("[]")
            whole = of == "int"
            if name in picks and (of == "data") == (name.endswith("_s") or name in ("dither_type", "resample_filter_uv", "filter", "channels", "profile")) and not (name == "matrix" and listed):
                p["values"] = picks[name]
            elif of == "bool":
                p["values"] = ["true = on", "false = off"]
            elif p["default"] == "HV":
                p["values"] = ["HV = both", "H = horizontal", "V = vertical"]
            elif name == "field" and plugin and ends[0] == 0 and ends[-1] == 3:
                p["values"] = ["0 = same rate, bottom first", "1 = same rate, top first", "2 = double rate, bottom first", "3 = double rate, top first"]
            elif plugin and whole and ON_OFF.fullmatch(name) and (ends == [0, 1] or ends == [None, None]):
                p["values"] = ["0 = off", "1 = on"]
            elif listed:
                p["values"] = [str(n) for n in ends]
            elif of in ("int", "float"):
                try:
                    default = float(p["default"])
                except ValueError:
                    if p["default"]:
                        continue
                    default = None
                low, high = ends
                guess = next((r for pattern, r in GUESS if pattern.fullmatch(name)), ())
                if name == "h" and not whole:
                    # The strength of non-local means, not a height.
                    guess = (0, 20)
                if not plugin and default and guess and not guess[1] / 100 <= default <= guess[1]:
                    guess = ()
                if guess and guess[0] == 0 and default and default > 0:
                    # Far beyond the usual value a slider would only be coarse.
                    guess = (0, min(guess[1], 10 * default))
                guess = QTGMC_RANGE.get(p["name"], guess) if f["key"] == "QTGMC" else guess
                if guess is None:
                    continue
                if not guess and default:
                    guess = (min(0, 4 * default), max(1, 4 * default) if abs(default) >= 0.1 else 10 * default)
                if high is None:
                    # A whole curve or table is not a matter of one number.
                    if array and not guess and low is None:
                        continue
                    high = max(guess[1] if guess else 0, (default or 0) * 2, (low or 0) * 4, 0 if guess else 100 if whole else 10)
                if low is None:
                    low = guess[0] if guess else 0
                    low = low if low < high else min(0, high - 1)
                if whole and high - low <= 8 and re.fullmatch("(?i).*(mode|type|algo|method|function|csp).*", name):
                    p["values"] = [str(n) for n in range(int(low), int(high) + 1)]
                elif low < high:
                    p["range"] = [low, high, 1 if whole else 0.25 if name in ("src_left", "src_top") else min(1, 10.0 ** math.floor(math.log10(min((high - low) / 100, abs(default or high) / 5))))]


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


def number_of(p):
    """Whether a parameter takes a "float", an "int" or a "bool"."""
    kinds = (type(p.default), p.annotation, *getattr(p.annotation, "__args__", ()))
    return next((t.__name__ for t in (float, int, bool) if t in kinds), "")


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
            "of": number_of(p),
        })
    return out


FIELD_TIP = {
    "field": "\nEmpty: taken from the file, with one frame per field (60i becomes 60p). 0 or 1: same frame rate, bottom or top field first. 2 or 3: double rate.",
    "order": "\nEmpty: taken from the file. 0: bottom field first. 1: top field first.",
}


def describe():
    out = []
    from vsdeinterlace import QTempGaussMC
    stages = "prefilter analyze denoise basic source_match lossless sharpen back_blend sharpen_limit final motion_blur"
    params = [
        {"name": "preset", "tip": "The presets of the original QTGMC, from the slowest and best to the fastest. Anything filled in below overrides the preset; empty means the preset decides.", "default": "Slow", "type": "enum", "values": list(PRESETS), "required": False},
        {"name": "fps", "tip": "normal: same frame rate. double: one frame per field (60i becomes 60p).", "default": "normal", "type": "enum", "values": ["normal", "double"], "required": False},
    ]
    for s in stages.split():
        params += python_params(getattr(QTempGaussMC, s), s + "__")
    by_preset = {n for p in PRESETS for n in preset_args(p)}
    out.append({"key": "QTGMC", "tab": "Deinterlacing", "tip": inspect.cleandoc(QTempGaussMC.__doc__ or ""), "params": params})
    for key, (_, tab, tip, params) in OWN.items():
        out.append({"key": key, "tab": tab, "tip": tip, "params": [
            {"name": name, "tip": text, "default": default, "type": "text", "values": [], "required": False}
            | ({"range": takes} if not isinstance(takes[0], str) else {"values": list(takes), "type": "text" if isinstance(takes, tuple) else "enum"})
            for name, default, takes, text in params]})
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
            params = [{"name": a[0], "tip": f"Type: {a[1]}" + ("" if "opt" in a else FIELD_TIP[a[0]] if a[0] in FIELD_ORDER else " (required)"), "default": "", "type": "text", "values": [], "required": "opt" not in a and a[0] not in FIELD_ORDER, "of": a[1]}
                      for a in args[1:] if a[1].rstrip("[]") in ("int", "float", "data")]
            if any(a[1].rstrip("[]") not in ("int", "float", "data") and "opt" not in a for a in args[1:]):
                continue
            out.append({"key": f"{plugin.namespace}.{f.name}", "tab": SPACE.get(plugin.namespace, "Others"), "tip": f"{plugin.name}\n{f.signature}", "params": params})
    friendly(out)
    for p in out[0]["params"]:
        # A shown default would be taken for the preset's, and typing that same value would not count as a change.
        if p["name"] in by_preset and p["type"] != "bool":
            p["default"] = ""
    name_filters(out)
    explain(out)
    for f in out:
        # Plugins with filters of many kinds have some of these too.
        if re.search("field interpolation|deinterlacer", f["title"]):
            f["tab"] = "Deinterlacing"
        f["order"] = ORDER.get(f["tab"], 65)
    # QTGMC and the Y/C delay stay first in their tabs.
    out[2:] = sorted(out[2:], key=lambda f: f["title"].lower())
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
    from vsaa import BWDIF, NNEDI3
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
    args.setdefault("denoise__func", lambda c, tr=1: core.vsfeel.DFTTest(c, sigma=8, tbsize=2 * tr + 1, planes=0))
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
        undo.enter_context(patch.object(BWDIF, "_deinterlacer_function", property(lambda self: GpuPlugin(core.bwdif).Bwdif)))
        done = run_qtgmc(clip, args, fps)
    return done if done.format.id == before.id else core.resize.Point(done, format=before.id)


def run_qtgmc(clip, args, fps):
    from vsdeinterlace import QTempGaussMC
    # The library's own choice needs a Python package that is not in the runtime. Luma only, as in the original.
    args.setdefault("denoise__func", lambda c, tr=1: core.neo_fft.FFT3D(c, sigma=2, bt=2 * tr + 1, planes=0))
    return QTempGaussMC(**args).bob(clip) if fps == "double" else QTempGaussMC(**args).deinterlace(clip)[::2]


# The presets of the original QTGMC script, with its numbers. Columns after the name: temporal radius of the search clip,
# of the first and of the last smoothing; shimmer repair of the search clip and of the output; interpolator, with NNEDI3's
# nsize and nns; sharpness limit radius; back blend; search clip blur; pel; block; overlap; search, its range, its pel range;
# chroma in the search; precise sharpening.
PRESETS = {p[0]: p[1:] for p in (
    ("Placebo",    2, 2, 3, 4, 4, (1, 2),  3, "BOTH",     3, 2, 16, 8,  3, 2, 2, True,  True),
    ("Very Slow",  2, 2, 2, 4, 4, (1, 2),  1, "PRELIMIT", 3, 2, 16, 8,  2, 2, 2, True,  True),
    ("Slower",     2, 2, 1, 4, 4, (1, 1),  1, "PRELIMIT", 3, 2, 16, 8,  2, 2, 2, True,  False),
    ("Slow",       2, 1, 1, 4, 4, (1, 1),  1, "NONE",     3, 2, 16, 8,  2, 2, 2, False, False),
    ("Medium",     2, 1, 1, 3, 4, (5, 1),  1, "NONE",     3, 1, 16, 8,  2, 2, 1, False, False),
    ("Fast",       2, 1, 0, 3, 4, (5, 0),  1, "NONE",     2, 1, 16, 8,  2, 2, 1, False, False),
    ("Faster",     1, 1, 0, 0, 4, (4, 0),  1, "NONE",     2, 1, 32, 16, 2, 2, 1, False, False),
    ("Very Fast",  1, 1, 0, 0, 4, (4, 0),  1, "NONE",     2, 1, 32, 8,  2, 1, 1, False, False),
    ("Super Fast", 1, 1, 0, 0, 3, (4, 0),  0, "NONE",     1, 1, 32, 8,  0, 1, 1, False, False),
    ("Ultra Fast", 1, 1, 0, 0, 3, "bwdif", 0, "NONE",     1, 1, 32, 8,  0, 1, 1, False, False),
    ("Draft",      0, 1, 0, 0, 0, "bob",   0, "NONE",     0, 1, 32, 8,  0, 1, 1, False, False),
)}


def preset_args(name):
    from vsaa import BWDIF, NNEDI3
    from vsdeinterlace import QTempGaussMC as Q
    from vskernels import Catrom
    tr0, tr1, tr2, rep0, rep2, edi, limit, blend, blur, pel, block, overlap, search, reach, pelsearch, chroma, precise = PRESETS[name]
    penalty = {"mvlambda": 100, "lsad": 400, "pnew": 25, "pzero": 25, "plevel": 0, "globalmv": True}
    args = {
        "prefilter__tr": tr0, "prefilter__mask_shimmer_args": {"erosion_distance": rep0},
        "prefilter__strength": ((0, 0), (1.83, 1), (1.96, 0.9), (1.96, 0.9))[blur],
        "analyze__preset": {
            "super_args": {"pel": pel, "sharp": 2},
            "analyze_args": {"search": search, "searchparam": reach, "pelsearch": pelsearch, "chroma": chroma, "satd": False, **penalty},
        },
        "analyze__blksize": block, "analyze__overlap": overlap, "analyze__refine": 0,
        "basic__tr": tr1, "final__tr": tr2, "final__mask_shimmer_args": {"erosion_distance": rep2},
        "basic__bobber": {"bwdif": BWDIF, "bob": Catrom}[edi]() if isinstance(edi, str) else NNEDI3(nsize=edi[0], nns=edi[1], qual=1),
        "sharpen__offset": int(precise), "back_blend__mode": Q.BackBlendMode[blend],
    }
    if blur < 3:
        args["prefilter__limit"] = (0, 0, 0)
    if limit:
        args["sharpen_limit__radius"] = limit
    else:
        # Without the limit the original sharpens half as much, and Draft not at all.
        args |= {"sharpen_limit__mode": Q.SharpenLimitMode.NONE, "sharpen__strength": 0 if name == "Draft" else 0.5}
    if name in ("Placebo", "Very Slow"):
        args |= {"denoise__mc_denoise": False, "denoise__stabilize": False, "denoise__deint": Q.NoiseDeintMode.WEAVE,
                 "basic__noise_restore": 0.3, "final__noise_restore": 0.1}
    return args


@functools.cache
def card():
    """Whether there is a graphics card that VapourSynth can use."""
    try:
        core.std.GPUUpload(core.std.BlankClip(width=16, height=16, length=1)).get_frame(0)
        return True
    except vs.Error as e:
        print(f"No usable graphics card, the processor does it: {e}", file=sys.stderr)
        return False


@functools.cache
def qtgmc_card():
    """Whether the card does all that QTGMC asks: some, as on a Mac, do only a part. It costs nothing, the real clip starts faster after it."""
    if not card():
        return False
    try:
        tiny = core.std.BlankClip(format=vs.YUV420P8, width=128, height=96, length=4)
        qtgmc_on_gpu(core.std.SetFieldBased(tiny, 2), preset_args("Slow"), "normal").get_frame(1)
        return True
    except Exception as e:
        print(f"This graphics card cannot run QTGMC, the processor does it: {e}", file=sys.stderr)
        return False


def qtgmc(clip, gpu=False, fps="normal", preset="Slow", **args):
    args = preset_args(preset) | args
    return qtgmc_on_gpu(clip, args, fps) if gpu and qtgmc_card() else run_qtgmc(clip, args, fps)


def yc_delay(clip, horizontal=0, vertical=0, move="both"):
    if clip.format.color_family != vs.YUV:
        raise ValueError("needs YUV")
    moved = core.resize.Spline36(clip, src_left=-horizontal, src_top=-vertical)
    return core.std.ShufflePlanes([clip, clip if move == "V" else moved, clip if move == "U" else moved], [0, 1, 2], vs.YUV)


def vectors(clip, distances, blksize=16, pel=2):
    """What MVTools needs: the clip prepared, and the movement from later and earlier frames, for each distance."""
    prepared = core.mv.Super(clip, pel=pel)
    return prepared, [[core.mv.Analyse(prepared, isb=back, delta=d, blksize=blksize, overlap=blksize // 2) for back in (True, False)] for d in distances]


def smdegrain(clip, tr=2, thsad=300, thsad_colour=150, contrasharp=True, prefilter="minblur", interlaced=False):
    from vsdenoise import Prefilter, mc_degrain
    from vsrgtools import contrasharpening

    def clean(c):
        done = mc_degrain(c, tr=tr, thsad=(thsad, thsad_colour), prefilter=Prefilter[prefilter.upper()])
        return contrasharpening(done, c) if contrasharp else done

    if not interlaced:
        return clean(clip)
    fields = core.std.SeparateFields(clip, tff=clip.get_frame(0).props.get("_FieldBased", 2) == 2)
    done = core.std.Interleave([clean(fields[::2]), clean(fields[1::2])])
    return core.std.CopyFrameProps(core.std.DoubleWeave(core.std.CopyFrameProps(done, fields))[::2], clip)


def spotless(clip, frames=1, thsad=10000, blksize=8):
    """Every frame between its neighbours, moved to where it is: what shows in only one of them is dirt."""
    prepared, found = vectors(clip, range(1, frames + 1), blksize)
    moved = [[core.mv.Compensate(clip, prepared, v, thsad=thsad) for v in pair] for pair in found]
    row = [pair[1] for pair in reversed(moved)] + [clip] + [pair[0] for pair in moved]
    return core.zsmooth.TemporalMedian(core.std.Interleave(row), radius=frames, scenechange=0)[frames :: len(row)]


def stabilize(clip, smoothness=1.0, max_move=16, borders="mirror", zoom=1.0):
    # By default it trusts little of what it measures on soft or noisy pictures, and does nothing.
    data = core.mv.DepanEstimate(clip, trust=0, dxmax=max_move, dymax=max_move)
    # The lower the frequency that still passes, the steadier. Method 1 looks at both sides of a frame, so it does not matter from where it is played.
    return core.mv.DepanStabilise(clip, data, cutoff=1 / smoothness, dxmax=max_move, dymax=max_move, initzoom=zoom, method=1, mirror=15 if borders == "mirror" else 0)


def begin(clip, start):
    """Without what FFMS2 repeats in the place of pictures that a recording lost at its beginning: the sound would come too early."""
    late = start - 0.5 / float(clip.fps or 25)
    first = next((n for n in range(min(60, clip.num_frames)) if clip.get_frame(n).props.get("_AbsoluteTime", start) >= late), 0)
    return clip[first:]


@functools.cache
def nnedi3_card():
    if not card():
        return False
    try:
        core.nnedi3vk.NNEDI3(core.std.BlankClip(format=vs.YUV420P8, width=128, height=96, length=1), field=1, dh=True).get_frame(0)
        return True
    except Exception as e:
        print(f"This graphics card cannot run NNEDI3, the processor does it: {e}", file=sys.stderr)
        return False


def enlarge(clip, width, height, gpu=False):
    """Doubles with NNEDI3 as often as needed, then goes to the size."""
    def doubled(now, goal):
        # From 480 to 2160 lines, 1920 are enough: 3840 took twice the memory and time for the last tenth.
        while goal > now * 1.15:
            now *= 2
        return min(now, goal)

    between = doubled(clip.width, width), doubled(clip.height, height)
    if between[0] > clip.width or between[1] > clip.height:
        from vsaa import NNEDI3
        # The library's own setting takes twice the time.
        clip = NNEDI3(nns=3, qual=1, gpu=gpu and nnedi3_card()).scale(clip, *between)
    return core.resize.Spline36(clip, width, height)


def antialias(clip, method="daa", passes=1):
    for _ in range(passes):
        if method == "daa":
            both = core.znedi3.nnedi3(core.std.SetFieldBased(clip, 2), field=3)
            mean = core.std.Merge(both[::2], both[1::2])
            sharp = core.std.MakeDiff(mean, core.zsmooth.RemoveGrain(mean, 11 if clip.width > 1100 else 20))
            done = core.std.MergeDiff(mean, core.zsmooth.Repair(sharp, core.std.MakeDiff(clip, mean), 13))
        else:
            done = clip
            for _ in range(2):
                # Twice the lines, then back: once for each direction.
                double = core.std.Transpose(core.znedi3.nnedi3(core.std.SetFieldBased(done, 0), field=0, dh=True))
                done = core.resize.Spline36(double, width=double.width // 2, src_left=0.5)
        clip = core.std.CopyFrameProps(done, clip)
    return clip


def frame_rate(clip, fps=60, method="flow"):
    from fractions import Fraction
    rate = Fraction(str(fps))
    if abs(round(rate * 1001 / 1000) * 1000 / 1001 - rate) < 0.001 and rate.denominator > 1:
        # 23.976 means 24000/1001.
        rate = Fraction(round(rate * 1001 / 1000) * 1000, 1001)
    if not clip.fps:
        raise ValueError("needs a constant frame rate")
    if not 1 <= rate <= 1000:
        raise ValueError("fps must be from 1 to 1000")
    prepared, [(later, earlier)] = vectors(clip, [1])
    make = core.mv.FlowFPS if method == "flow" else core.mv.BlockFPS
    return make(clip, prepared, later, earlier, num=rate.numerator, den=rate.denominator)


def tweak(clip, brightness=0, contrast=1.0, gamma=1.0, saturation=1.0, hue=0):
    f = clip.format
    if f.color_family == vs.RGB:
        raise ValueError("needs YUV")
    unit = 1 / 255 if f.sample_type == vs.FLOAT else 1 << (f.bits_per_sample - 8)
    # Floating point has no room for black and white margins: it goes from 0 to 1.
    low, span = (0, 255 * unit) if f.sample_type == vs.FLOAT or clip.get_frame(0).props.get("_Range") == 1 else (16 * unit, 219 * unit)
    luma = f"x {low} - {span} / {contrast} * {brightness / 100} +"
    if gamma != 1:
        luma += f" 0 max {1 / gamma} pow"
    luma = core.std.Expr(core.std.ShufflePlanes(clip, 0, vs.GRAY), f"{luma} {span} * {low} +")
    if f.color_family == vs.GRAY:
        return luma
    middle = 0 if f.sample_type == vs.FLOAT else 128 * unit
    u, v = (core.std.ShufflePlanes(clip, n, vs.GRAY) for n in (1, 2))
    c, s = saturation * math.cos(math.radians(hue)), saturation * math.sin(math.radians(hue))
    turned = lambda a, b: core.std.Expr([u, v], f"x {middle} - {a} * y {middle} - {b} * + {middle} +")
    return core.std.ShufflePlanes([luma, turned(c, s), turned(-s, c)], [0, 0, 0], vs.YUV, clip)


# Filters made here: function, kind, what it does, and its parameters (name, default, range or choices, what it does). Choices as a tuple allow others.
OWN = {
    "YCDelay": (yc_delay, "Colour", "Moves the colour against the picture, as needed for tapes whose colour comes late (chroma shift). The luma is not touched.", [
        ("horizontal", "0", [-16, 16, 0.25], "In pixels of the picture, fractions too. Above 0 the colour goes right, below 0 left."),
        ("vertical", "0", [-16, 16, 0.25], "In pixels of the picture, fractions too. Above 0 the colour goes down, below 0 up."),
        ("move", "both", ["both", "U", "V"], "Which colour planes to move.")]),
    "SMDegrain": (smdegrain, "Noise", "Removes noise by following the movement over several frames, then gives back the sharpness that was lost.", [
        ("tr", "2", [1, 6, 1], "Frames looked at before and after each one. More removes more noise and takes longer."),
        ("thsad", "300", [50, 1500, 10], "How different two blocks may be and still be mixed. Higher removes more noise and may smear."),
        ("thsad_colour", "150", [50, 1500, 10], "The same for the colour."),
        ("contrasharp", "true", ["true", "false"], "Gives back the sharpness lost, never more than the source had."),
        ("prefilter", "minblur", ["none", "minblur", "gauss", "nlmeans", "bm3d"], "Cleans a copy that is used only to find the movement. Helps when the noise is strong."),
        ("interlaced", "false", ["true", "false"], "For video that stays interlaced: treats the two fields apart.")]),
    "SpotLess": (spotless, "Others", "Removes dust, dirt and spots that show in a single frame, and follows the movement so that moving things stay.", [
        ("frames", "1", [1, 3, 1], "Frames looked at before and after each one. More also removes dirt that lasts longer, and may erase fast small things."),
        ("thsad", "10000", [500, 20000, 100], "How different a block may be and still be cleaned. Lower protects fast movement and leaves more dirt."),
        ("blksize", "8", ["8", "16", "32"], "Size of the blocks that are followed. Larger is faster and suits large pictures.")]),
    "Stabilize": (stabilize, "Others", "Calms the shake of a handheld camera and the weave of scanned film.", [
        ("smoothness", "1", [0.5, 10, 0.1], "Higher is steadier. Too high fights with movements that the camera makes on purpose."),
        ("max_move", "16", [1, 100, 1], "The most the picture may be moved, in pixels."),
        ("borders", "mirror", ["mirror", "black"], "What fills the edges that become free."),
        ("zoom", "1", [1, 1.2, 0.01], "Enlarges the picture a little, which hides the edges.")]),
    "Antialias": (antialias, "Aliasing", "Smooths stair steps on slanted lines.", [
        ("method", "daa", ["daa", "santiag"], "daa keeps more detail. santiag is stronger and a little softer."),
        ("passes", "1", [1, 4, 1], "How many times it is applied.")]),
    "FrameRate": (frame_rate, "Frames and subtitles", "Changes the frame rate by making new frames in between, so that movement stays smooth. The duration stays the same.", [
        ("fps", "60", ("24000/1001 = 23.976", "24", "25", "30000/1001 = 29.97", "30", "48", "50", "60000/1001 = 59.94", "60", "120"), "The new frame rate. Others can be typed."),
        ("method", "flow", ["flow", "blocks"], "flow: smoother. blocks: rougher, but thin things tear less.")]),
    "Tweak": (tweak, "Colour", "Sets brightness, contrast, gamma, saturation and hue.", [
        ("brightness", "0", [-50, 50, 1], "Above 0 lighter, below 0 darker."),
        ("contrast", "1", [0, 3, 0.01], "1 is unchanged."),
        ("gamma", "1", [0.2, 4, 0.01], "Above 1 opens the shadows, below 1 closes them. Black and white stay."),
        ("saturation", "1", [0, 3, 0.01], "1 is unchanged, 0 is black and white."),
        ("hue", "0", [-180, 180, 1], "Turns the colours, in degrees.")]),
}


def enums(func, args):
    """Names of enum members become members."""
    for p in params_of(inspect.unwrap(func)):
        e = enum_of(p.annotation)
        if e and isinstance(args.get(p.name), str) and args[p.name] in e.__members__:
            args[p.name] = e[args[p.name]]


# Fields that some plugins insist on although the file tells: which field comes first, plus 2 for one frame per field.
FIELD_ORDER = {"field": 2, "order": 0}


# Filters that want a number for every plane (left alone, treated) and not a list of planes.
PER_PLANE = {"rdfl.ReduceFlicker": (0, 1), "vcm.SaltPepper": (0, 1), "vcm.Veed": (0, 1), "fmtc.bitdepth": (2, 3), "fmtc.matrix": (2, 3), "fmtc.resample": (2, 3)}


def call(key, clip, args, gpu):
    if key == "QTGMC":
        from vsdeinterlace import QTempGaussMC
        for stage in {n.partition("__")[0] for n in args if "__" in n}:
            part = {n.partition("__")[2]: v for n, v in args.items() if n.startswith(stage + "__")}
            enums(getattr(QTempGaussMC, stage), part)
            args.update({f"{stage}__{n}": v for n, v in part.items()})
        return qtgmc(clip, gpu, **args)
    if key in OWN:
        return OWN[key][0](clip, **args)
    space, name = key.split(".")
    if "placebo" in key and (sys.platform == "darwin" or not card()):
        # Without a card libplacebo ends the whole process, and on macOS it does not find the one that is there.
        if name != "placebo_deband":
            raise ValueError("needs a graphics card with Vulkan, and does not work on macOS")
        from vsdeband import f3k_deband
        times = lambda v, n: [x * n for x in v] if isinstance(v, (list, tuple)) else v * n
        same = {n: args[n] for n in ("planes",) if n in args}
        # Measured on a dark gradient: 4 there does about what 256 does here.
        return f3k_deband(clip, min(max(round(args.get("radius", 16)), 1), 255), times(args.get("thr", 3), 64), times(args.get("grain", 0), 8), **same)
    if space in SETS:
        f = getattr(__import__(space), name)
        enums(f, args)
        for p in params_of(inspect.unwrap(f)):
            if isinstance(p.default, tuple) and isinstance(args.get(p.name), (int, float)):
                args[p.name] = (args[p.name],) * len(p.default)
        if name == "fine_sharp" and "cstr" not in args:
            # Its own way to choose this needs a Python package that is not in the runtime. The same table, with straight lines.
            table = [(0, 0), (0.5, 0.1), (1, 0.6), (2, 0.9), (2.5, 1), (3, 1.1), (3.5, 1.15), (4, 1.2), (8, 1.249), (255, 1.5)]
            s = min(max(args.get("sstr", 2), 0), 255)
            (a, u), (b, v) = next(pair for pair in zip(table, table[1:]) if s <= pair[1][0])
            args["cstr"] = u + (v - u) * (s - a) / (b - a)
        return f(clip, **args)
    if "planes" in args:
        chosen = args["planes"] if isinstance(args["planes"], list) else [args["planes"]]
        if key in PER_PLANE:
            args["planes"] = [PER_PLANE[key][n in chosen] for n in range(clip.format.num_planes)]
        elif key == "placebo.Deband":
            args["planes"] = sum(1 << n for n in chosen)
    if name == "TTempSmooth":
        # Looking for scene changes takes a plugin that no longer exists.
        args.setdefault("scthresh", 0)
    if name == "FFT3D":
        # Blocks may overlap by half at most, and two sliders do not know of each other.
        for size, over in (("bw", "ow"), ("bh", "oh")):
            half = args.get(size, 32) // 2
            if args.get(over, 0) > half:
                args[over] = half
    f = getattr(getattr(core, space), name)
    if "scenechange:int" in f.signature and args.get("scenechange", 1):
        # They want the cuts marked in the frames.
        full = convert(clip, vs.GRAY8) if clip.format.color_family == vs.RGB else clip
        stats = core.std.PlaneStats(full[0] + full[:-1], full)
        cuts = core.akarin.PropExpr([stats, stats[1:]], lambda: {"_SceneChangePrev": "x.PlaneStatsDiff 0.1 > 1 0 ?", "_SceneChangeNext": "y.PlaneStatsDiff 0.1 > 1 0 ?"})
        clip = core.std.CopyFrameProps(clip, cuts, props=["_SceneChangePrev", "_SceneChangeNext"])
    for p, rate in FIELD_ORDER.items():
        if re.search(rf"\b{p}:int;", f.signature) and p not in args:
            args[p] = rate + (clip.get_frame(0).props.get("_FieldBased", 2) == 2)
    return f(clip, **args)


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
        raise RuntimeError(f"{key}: region, merge and range only work with filters that keep the frame size and the number of frames")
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


def keep(clip, cuts, frames):
    """Only the given ranges, "0-99; 500-800", in frames of the source. Filters may have changed how many there are."""
    rate = len(clip) / frames
    parts = [p.partition("-") for p in cuts.split(";") if p.strip()]
    parts = [clip[round(int(a) * rate):round((int(b) + 1) * rate)] for a, _, b in parts if round(int(a) * rate) < min(len(clip), round((int(b) + 1) * rate))]
    if not parts:
        raise ValueError("The cuts leave nothing of the video")
    return core.std.Splice(parts)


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
    if mode == "pipe":
        # One frame per thread ahead, but not gigabytes of them: in 4K that went over the memory limit of the job.
        size = out.width * out.height * out.format.bytes_per_sample * out.format.num_planes
        out.output(sys.stdout.buffer, y4m=True, prefetch=min(core.num_threads, max(4, 300_000_000 // size)))
        return
    serve([vs.get_output(1).clip, out])


class Buffer:
    """Makes the frames after the one on screen before they are asked for, and keeps the made ones while there is room."""
    def __init__(self, clip, limit):
        self.clip, self.held, self.at, self.want = clip, {}, 0, 1
        self.room = max(16, int(limit // (clip.width * clip.height * 3)))
        self.changed = threading.Condition()
        threading.Thread(target=self.fill, daemon=True).start()

    def end(self):
        return min(self.at + min(self.want, self.room - 8), self.clip.num_frames)

    def made(self, n):
        return n in self.held and self.held[n].done()

    def wake(self, _):
        with self.changed:
            self.changed.notify()

    def request(self, n):
        if n not in self.held:
            if len(self.held) >= self.room:
                spare = [i for i in self.held if not self.at <= i < self.end()]
                del self.held[max(spare, key=lambda i: abs(i - self.at))]
            self.held[n] = self.clip.get_frame_async(n)
            self.held[n].add_done_callback(self.wake)
        return self.held[n]

    def fill(self):
        with self.changed:
            while True:
                missing = (i for i in range(self.at, self.end()) if i not in self.held)
                n = next(missing, None) if sum(not f.done() for f in self.held.values()) < 8 else None
                if n is None:
                    self.changed.wait()
                else:
                    self.request(n)

    def get(self, n, want):
        with self.changed:
            self.at, self.want = n, want
            frame = self.request(n)
            self.changed.notify()
        return frame.result()

    def state(self):
        """How many frames from here on are made, and how many will be."""
        with self.changed:
            ready = next((i for i in range(self.at, self.clip.num_frames) if not self.made(i)), self.clip.num_frames) - self.at
            return ready, max(ready, self.end() - self.at)


def cache_size():
    """Megabytes for the frames filters share. VapourSynth goes well over it, so it follows the free memory.

    QTGMC and five more filters on SD video: 24 fps with 600, 57 with 1000, 77 with 1500, which took 0.5 GB more in all.
    """
    import psutil
    return int(min(max(psutil.virtual_memory().available / 3e6, 600), 2000))


def serve(clips):
    """Answers each "frame times ahead" on stdin: that part of the source's frames, each divided into `times`, with so many seconds made ahead.

    The answer is a line, "width height width height fps ready goal" (the rate of the result as two numbers, then the state
    of the buffer), and the red, green and blue planes of the original and the result. "?" is answered with "ready goal" alone.
    """
    import numpy
    import psutil

    # Plugins may print; that must not end up among the pictures.
    answer = os.fdopen(os.dup(1), "wb")
    os.dup2(2, 1)
    rate = (clips[1].fps.numerator, clips[1].fps.denominator)
    source, result = (convert(c, vs.RGB24) for c in clips)
    free = psutil.virtual_memory().available
    buffer = Buffer(result, min(2e9, free / 3))
    ahead, last = {}, None
    for line in sys.stdin:
        if line.strip() == "?":
            answer.write(b"%d %d\n" % buffer.state())
            answer.flush()
            continue
        n, times, seconds = map(int, line.split())
        n = min(n, source.num_frames * times - 1)
        # The original is quick to read, so only a few are made ahead when it is played in order.
        here = n // times
        wanted = range(here, min(here + (8 if last in (here, here - 1) else 1), source.num_frames))
        ahead = {i: ahead.get(i) or source.get_frame_async(i) for i in wanted}
        after = min(n * result.num_frames // (source.num_frames * times), result.num_frames - 1)
        frames = [ahead[here].result(), buffer.get(after, max(1, int(seconds * rate[0] / rate[1] if rate[0] else seconds * 25)))]
        answer.write(b"%d %d %d %d %d %d %d %d\n" % (*(v for f in frames for v in (f.width, f.height)), *rate, *buffer.state()))
        for f in frames:
            for p in range(3):
                answer.write(numpy.asarray(f[p]).tobytes())
        answer.flush()
        last = here


if __name__ == "__main__":
    main()
