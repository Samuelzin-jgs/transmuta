"""Writes CREDITS.md from what is really in a runtime made by pacote.py on Linux. Usage: python3 creditos.py RUNTIME > CREDITS.md"""
import email
import glob
import os
import sys

RUNTIME = sys.argv[1]
PACKAGES = f"{RUNTIME}/lib/python3.14/site-packages"
H = "HomeOfVapourSynthEvolution/VapourSynth-"
# Packages that do not say where they come from: (author, repository on GitHub, licence when missing or too long).
KNOWN = {
    "cdef": ("Akatsumekusa", "Akatmks/vapoursynth-cdef", ""),
    "assrender": ("pinterf, vadosnaprimer", "pinterf/assrender", "not declared"),
    "autolevels": ("Selur, frustum, Theodor Anschütz", "Selur/AutoLevels", ""),
    "awarpsharp2": ("dubhater, SEt, Selur (this version)", "Selur/vapoursynth-awarpsharp2", "GPL"),
    "awarpsharpmt": ("Selur, jpsdr", "Selur/aWarpSharpMT", ""),
    "cranexpr": ("sgt0", "sgt0/cranexpr", ""),
    "deblockpp7": ("HolyWu", H + "DeblockPP7", "GPL-3.0"),
    "deen": ("Selur, Marc FD", "Selur/Deen", ""),
    "deflicker": ("Selur, Fizick, pinterf", "Selur/Deflicker", ""),
    "defreq": ("Selur, Kraz3yIvan", "Selur/DeFreqPlus", ""),
    "despot": ("Selur, vapoursynth/despot", "Selur/despot", ""),
    "dpid": ("WolframRhodium, Nicolas Weber, Sandra C. Amend", "WolframRhodium/VapourSynth-dpid", "BSD-3-Clause"),
    "dust": ("Selur, schpuppa-art, Steady", "Selur/Dust", ""),
    "eedi2": ("HolyWu, Selur (this version)", "Selur/VapourSynth-EEDI2", "GPL-2.0"),
    "exblend": ("Selur, StainlessS", "Selur/ExBlend", ""),
    "frfun7": ("dubhater, Selur (this version)", "Selur/vapoursynth-frfun7", "GPL"),
    "ftf": ("IFeelBloated", "IFeelBloated/Fix-Telecined-Fades", "GPL-3.0"),
    "hqdn3d": ("Hinterwaeldlers, Selur (this version)", "Selur/vapoursynth-hqdn3d", "GPL"),
    "hysteresis": ("sgt0", "sgt0/vapoursynth-hysteresis", ""),
    "lghost": ("HolyWu", H + "LGhost", "GPL-3.0"),
    "neo-minideen": ("dubhater, HomeOfAviSynthPlusEvolution", "HomeOfAviSynthPlusEvolution/MiniDeen", ""),
    "neo-vague-denoiser": ("HomeOfAviSynthPlusEvolution", "HomeOfAviSynthPlusEvolution/neo_Vague_Denoiser", "GPL-2.0"),
    "oxidctf": ("sgt0", "sgt0/oxidctf", ""),
    "realcugan-ncnn-vulkan": ("Kiyamou, nihui, bilibili, Selur (this version)", "Selur/VapourSynth-RealCUGAN-ncnn-Vulkan", ""),
    "realsr-ncnn-vulkan": ("Kiyamou, nihui, Selur (this version)", "Selur/VapourSynth-RealSR-ncnn-Vulkan", ""),
    "reduceflicker": ("chikuzen, Selur (this version)", "Selur/ReduceFlicker", "LGPL"),
    "retinex": ("mawen1250, Selur (this version)", "Selur/VapourSynth-Retinex-api4", "GPL-3.0"),
    "remapframes": ("Irrational Encoding Wizardry, Selur (this version)", "Selur/Vapoursynth-RemapFrames", ""),
    "smoothuv": ("dubhater", "dubhatervapoursynth/vapoursynth-smoothuv", "GPL"),
    "srmd-ncnn-vulkan": ("Kiyamou, nihui, Selur (this version)", "Selur/VapourSynth-SRMD-ncnn-Vulkan", ""),
    "vcm": ("vcmohan, Selur (this version)", "Selur/vcm", "GPL"),
    "vfrtocfr": ("Irrational Encoding Wizardry", "Irrational-Encoding-Wizardry/Vapoursynth-VFRToCFR", ""),
    "vsnoise": ("wwww-wwww", "wwww-wwww/vs-noise", "GPL-3.0"),
    "zsmooth": ("adworacz", "adworacz/zsmooth", ""),
} | {n: ("dnjulek", "dnjulek/vapoursynth-zip", "") for n in ("vszip", "vszipcl", "vszipcu")}
# Files of the plugins folder that belong to no package.
LOOSE = {
    "addgrain": ("AddGrain", "HolyWu", H + "AddGrain", "GPL-3.0"),
    "ac_filter_vs": ("Anime4KCPP", "TianZerL", "TianZerL/Anime4KCPP", "GPL-3.0"),
    "avsinpaint": ("AvsInpaint", "pinterf", "pinterf/AvsInpaint", "GPL-2.0"),
    "removedirt": ("RemoveDirt", "pinterf", "pinterf/RemoveDirt", "GPL-2.0"),
    "tcanny": ("TCanny", "HolyWu", H + "TCanny", "GPL-3.0"),
    "tcannyx": ("TCannyX", "AmusementClub", "AmusementClub/vapoursynth-tcannyx", "GPL-3.0"),
    "neo-fft": ("neo-fft", "HomeOfAviSynthPlusEvolution", "HomeOfAviSynthPlusEvolution/neo-fft", "GPL-2.0"),
    "neo-smo": ("neo-smo", "HomeOfAviSynthPlusEvolution", "HomeOfAviSynthPlusEvolution/neo-smo", "GPL-2.0"),
}


def package(folder):
    with open(f"{folder}/METADATA", errors="replace") as f:
        m = email.message_from_file(f)
    name = m["Name"].removeprefix("vapoursynth-")
    author, repo, licence = KNOWN.get(name, ("", "", ""))
    link = f"https://github.com/{repo}" if repo else m["Home-page"] or next(
        (u.split(",")[-1].strip() for u in m.get_all("Project-URL", [])), "")
    link = link.removesuffix(".git").removesuffix("/issues")
    # Without addresses: a name is enough credit.
    author = author or m["Author"] or (m["Author-Email"] or "").split("<")[0].strip(' "')
    if not author or "@" in author or author.endswith("Contributors"):
        author = link.split("/")[3] if "git" in link else ""
    # The package may name only who packed it.
    owner = link.split("/")[3] if "https://github.com/" in link else ""
    if owner.lower() not in author.lower() and not owner.startswith(("HomeOf", "Jaded", "myrsloik")) and name not in KNOWN:
        author += f", {owner}"
    listed = [c.split("::")[-1].strip() for c in m.get_all("Classifier", []) if c.startswith("License")]
    licence = licence or m["License-Expression"] or (m["License"] or "").split("\n")[0] or ", ".join(listed) or "?"
    return name, m["Version"], author, licence.replace("LicenseRef-NVIDIA-Proprietary", "NVIDIA (redistributable)"), link


def main():
    rows = [package(d) for d in glob.glob(f"{PACKAGES}/*.dist-info") if not d.split("/")[-1].startswith("pip-")]
    owned = set()
    for record in glob.glob(f"{PACKAGES}/*.dist-info/RECORD"):
        with open(record) as f:
            owned |= {line.split(",")[0] for line in f}
    for path in glob.glob(f"{PACKAGES}/vapoursynth/plugins/*.so"):
        if os.path.relpath(path, PACKAGES) not in owned:
            name, author, repo, licence = LOOSE[os.path.basename(path).removesuffix(".so").removeprefix("lib").lower()]  # A new plugin needs its credit here.
            rows.append((name, "", author, licence, f"https://github.com/{repo}"))
    missing = [r[0] for r in rows if not (r[2] and r[3] and r[4]) or "?" in r[3]]
    if missing:
        sys.exit(f"Credit incomplete: {missing}")
    print("""# Credits

Transmuta is a window and an engine on top of the work of these people. Thank you all.

- **Hybrid**, by Selur: the layout of the window comes from it, and so does the set of plugins, which he collected and built.
- **FFmpeg** (GPL-3.0): reads, encodes and writes the videos. https://ffmpeg.org. Built by [BtbN](https://github.com/BtbN/FFmpeg-Builds) (Linux), [Gyan Doshi](https://www.gyan.dev/ffmpeg/builds/) (Windows) and [Martin Riedl](https://ffmpeg.martin-riedl.de) (macOS), where the source and build scripts are.
- **VapourSynth** and its plugins: every filter. The table below names the people behind each.
- **FFTW** (GPL-2.0-or-later), by Matteo Frigo and Steven G. Johnson: https://fftw.org
- **MoltenVK** (Apache-2.0), only on macOS, by The Brenwill Workshop and Khronos: https://github.com/KhronosGroup/MoltenVK
- **BusyBox** (GPL-2.0), only on Windows, version FRP-6354-g5f09fb446, built by [Ron Yorston](https://frippery.org/busybox/); source: https://github.com/rmyorston/busybox-w32
- **vhs-decode** and **tbc-video-export**, by oyvindln, harrypm, JuniorIsAJitterbug and others: the 4fsc sizes and pixel shapes.
- **Python** (PSF-2.0): https://python.org
- **python-build-standalone**, by Astral: the Python in the package. https://github.com/astral-sh/python-build-standalone
- **egui**, by Emil Ernerfeldt, and the other Rust libraries listed in `Cargo.toml`.

## Plugins and libraries in the package

The licence texts that came with each are in the `*.dist-info` folders of `runtime`. A few do not exist for every system; `runtime/missing.txt` names them.
The source code is at the address given; `plugins.txt` has the exact version or commit of each.

| Name | Version | Authors | Licence | Address |
|---|---|---|---|---|""")
    for row in sorted(rows, key=lambda r: r[0].lower()):
        print("| " + " | ".join(row) + " |")


main()
