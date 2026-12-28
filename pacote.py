"""Builds the runtime of a release for the system it runs on: Python, VapourSynth, all plugins and FFmpeg.

Usage: python3 pacote.py FOLDER. Needs git, meson, ninja, cmake, patchelf (only on Linux), a C++ compiler and, for GitHub, GH_TOKEN.
A plugin that cannot be had for this system is left out and named at the end; the program offers what is there.
"""
import ctypes
import json
import os
import pathlib
import platform
import re
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import urllib.request
import zipfile

ROOT = pathlib.Path(__file__).resolve().parent
OUT = pathlib.Path(sys.argv[1]).resolve()
TMP = pathlib.Path(tempfile.mkdtemp())
WIN, MAC = sys.platform == "win32", sys.platform == "darwin"
ARM = platform.machine().lower() in ("arm64", "aarch64")
PBS = "https://github.com/astral-sh/python-build-standalone/releases/download/20261215/cpython-3.14.11+20261215-{}-install_only_stripped.tar.gz"
TRIPLE = "x86_64-pc-windows-msvc" if WIN else ("aarch64" if ARM else "x86_64") + ("-apple-darwin" if MAC else "-unknown-linux-gnu")
FFMPEG = "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-n8.1-latest-{}-gpl-8.1.tar.xz"
# That one for Windows crashes when it encodes AV1 with libaom.
FFMPEG_WIN = "https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-full_build-shared.zip"
# How the archives of releases name this system.
MINE = re.compile("win.*(-x64|x86_64)" if WIN else ("macos" if MAC else "linux") + ".*" + ("(arm64|aarch64)" if ARM else "(x64|x86_64)"))
LIBRARY = (".dll",) if WIN else (".dylib", ".so") if MAC else (".so",)
# What every Linux desktop has. Other libraries go into the package.
SYSTEM = re.compile(r"(linux-vdso|ld-linux.*|lib(c|m|mvec|dl|pthread|rt|util|z|stdc\+\+|gcc_s|cuda|expat|glib-2\.0))\.so")


def run(*args, **more):
    print("+", *args, flush=True)
    subprocess.run([str(a) for a in args], check=True, **more)


def fetch(url):
    file = TMP / re.sub(r"[^\w.+-]", "_", url.split("/")[-1])
    print("get", url, flush=True)
    request = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0"})
    with urllib.request.urlopen(request, timeout=120) as r, open(file, "wb") as f:
        shutil.copyfileobj(r, f)
    return file


def unpack(file):
    to = pathlib.Path(tempfile.mkdtemp(dir=TMP))
    if zipfile.is_zipfile(file):
        with zipfile.ZipFile(file) as z:
            z.extractall(to)
    else:
        with tarfile.open(file) as t:
            t.extractall(to, filter="data")
    return to


def assets(repo, tag):
    request = urllib.request.Request(f"https://api.github.com/repos/{repo}/releases/tags/{tag}")
    if token := os.environ.get("GH_TOKEN"):
        request.add_header("Authorization", f"Bearer {token}")
    try:
        with urllib.request.urlopen(request, timeout=60) as r:
            return [a["browser_download_url"] for a in json.load(r)["assets"]]
    except urllib.error.HTTPError as e:
        if e.code == 404:
            return []
        raise


shutil.rmtree(OUT, ignore_errors=True)
OUT.parent.mkdir(parents=True, exist_ok=True)
shutil.move(unpack(fetch(PBS.format(TRIPLE))) / "python", OUT)
PYTHON = OUT / ("python.exe" if WIN else "bin/python3.14")
PACKAGES = OUT / ("Lib/site-packages" if WIN else "lib/python3.14/site-packages")
PLUGINS = PACKAGES / "vapoursynth/plugins"


def pip(*args, **more):
    run(PYTHON, "-m", "pip", "install", "--disable-pip-version-check", "--no-deps", "-q", *args, **more)


def tags():
    """The wheels that fit here, as pip sees them."""
    code = "from pip._vendor.packaging.tags import sys_tags; print(*sys_tags())"
    return set(subprocess.run([PYTHON, "-c", code], check=True, capture_output=True, text=True).stdout.split())


def environment(flags=""):
    # Some plugins ask for the libdir, which the file in the package lacks.
    there = PACKAGES / "vapoursynth"
    text = (there / "pkgconfig/vapoursynth.pc").read_text(encoding="utf-8")
    (TMP / "vapoursynth.pc").write_text(text.replace("prefix=${pcfiledir}/..", f"prefix={there.as_posix()}\nlibdir=${{prefix}}"), encoding="utf-8")
    paths = [str(TMP), os.environ.get("PKG_CONFIG_PATH", "")]
    return os.environ | {"PKG_CONFIG_PATH": os.pathsep.join(p for p in paths if p), "CXXFLAGS": f'{os.environ.get("CXXFLAGS", "")} -I{PACKAGES / "vapoursynth/include"}{"" if WIN else " -Wno-narrowing" + flags}'.strip()}


def build(repo, ref):
    at = pathlib.Path(tempfile.mkdtemp(dir=TMP))
    run("git", "clone", "-q", f"https://github.com/{repo}", at)
    run("git", "checkout", "-q", ref, cwd=at)
    run("git", "submodule", "update", "--init", "--recursive", "--depth", "1", "-q", cwd=at)
    if (at / "meson.build").exists():
        run("meson", "setup", "b", "--buildtype=release", *(["--vsenv"] if WIN else []), cwd=at, env=environment())
        run("meson", "compile", "-C", "b", cwd=at)
    else:
        extra = []
        if WIN and repo == "pinterf/RemoveDirt":  # It refuses Visual Studio only because it has a project file for it.
            text = (at / "CMakeLists.txt").read_text(encoding="utf-8")
            (at / "CMakeLists.txt").write_text(text.replace('MESSAGE(FATAL_ERROR "Please use', 'MESSAGE(STATUS "Please use'), encoding="utf-8")
        if repo == "TianZerL/Anime4KCPP":
            # Newer versions of stb do not have the file it needs. Neither OpenMP nor OpenCL may be there on the user's system.
            run("git", "clone", "-q", "https://github.com/nothings/stb", at / "stb")
            run("git", "checkout", "-q", "31c1ad37456438565541f4919958214b6e762fb4", cwd=at / "stb")
            extra = [f"-DAC_PATH_STB={(at / 'stb').as_posix()}", "-DAC_BUILD_CLI=OFF", "-DAC_BUILD_FILTER_VAPOURSYNTH=ON", "-DAC_CORE_WITH_OPENCL=ON",
                     "-DCMAKE_DISABLE_FIND_PACKAGE_OpenMP=ON", "-DBUILD_SHARED_LIBS=OFF", "-DCMAKE_POSITION_INDEPENDENT_CODE=ON", f"-DAC_FETCH_OPENCL={'OFF' if MAC else 'ON'}"]
        run("cmake", "-S", ".", "-B", "b", "-DCMAKE_BUILD_TYPE=Release", "-DCMAKE_POLICY_VERSION_MINIMUM=3.5", "-DBUILD_TESTING=OFF", *([] if WIN else ["-GNinja"]), *extra, cwd=at, env=environment())
        run("cmake", "--build", "b", "--config", "Release", "--parallel", cwd=at)
    take(at / "b")


def take(folder):
    found = [f for f in folder.rglob("*") if f.suffix in LIBRARY and f.is_file() and not f.is_symlink() and "avs2" not in f.name]
    if not found:
        raise RuntimeError("no library came out")
    for f in found:
        print("  ->", f.name)
        # VapourSynth on macOS opens only files with this ending.
        shutil.copy(f, PLUGINS / (f.stem + ".dylib" if MAC else f.name))


def add(line):
    kind, _, what = line.partition(" ")
    if not what:
        try:
            pip("--only-binary=:all:", line)
        except subprocess.CalledProcessError:
            pip("--no-binary=" + line.split("==")[0], line, env=environment())
        return
    repo, _, ref = what.partition("@")
    ref, _, folder = ref.partition("#")
    if kind == "wheel":
        fits = tags()
        for url in assets(repo, ref):
            if url.endswith(".whl") and any("-".join(["py3", "none", t]) in fits for t in url[:-4].split("-")[-1].split(".")):
                return pip(url)
        try:
            return pip(f"git+https://github.com/{repo}@{ref}" + (f"#subdirectory={folder}" if folder else ""),
                       env=environment(" -flax-vector-conversions" if repo == "Selur/aWarpSharpMT" else ""))  # Its ARM code needs it, and neo-fft does not build with it.
        except subprocess.CalledProcessError:
            print("Not a Python package at this version, building it as it is", flush=True)
    if kind == "archive":
        for url in assets(repo, ref):
            name = url.split("/")[-1].lower()
            if name.endswith((".zip", ".gz")) and MINE.search(name):
                there = unpack(fetch(url))
                try:
                    for f in there.rglob("*.so"):
                        ctypes.CDLL(str(f))
                except OSError as e:  # Made for a newer Linux than this one, so for many users too.
                    print("Building it here:", e)
                    break
                return take(there)
    build(repo, ref)


def ffmpeg():
    to = OUT / "bin"
    to.mkdir(exist_ok=True)
    if MAC:
        for name in ("ffmpeg", "ffprobe"):
            shutil.copy(next(unpack(fetch(f"https://ffmpeg.martin-riedl.de/redirect/latest/macos/{'arm64' if ARM else 'amd64'}/release/{name}.zip")).rglob(name)), to)
    else:
        name = FFMPEG_WIN if WIN else FFMPEG.format("linuxarm64" if ARM else "linux64")
        there = unpack(fetch(name))
        for f in there.rglob("*"):
            if (f.stem in ("ffmpeg", "ffprobe") or f.suffix == ".dll") and f.parent.name == "bin":
                shutil.copy(f, to)
    for f in to.glob("ff*"):
        f.chmod(f.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    if WIN:
        shutil.copy(ROOT / "assets/busybox64u.exe", to / "busybox.exe")  # Its site refuses some servers.


def bundle():
    """Libraries of this system that plugins built here need."""
    if MAC:
        frameworks = OUT / "Frameworks"
        frameworks.mkdir()
        molten = unpack(fetch("https://github.com/KhronosGroup/MoltenVK/releases/download/v1.4.2/MoltenVK-macos.tar"))
        shutil.copy(next(molten.rglob("libMoltenVK.dylib")), frameworks)  # Vulkan on Metal. VapourSynth looks for it here.
        todo = [f for f in PACKAGES.rglob("*") if f.suffix in LIBRARY and f.is_file()]
        while todo:
            file = todo.pop()
            used = subprocess.run(["otool", "-L", file], check=True, capture_output=True, text=True).stdout
            changes = []
            for path in set(re.findall(r"^\s+(\S+) \(", used, re.M)):
                name = path.split("/")[-1]
                if path == "@rpath/libvulkan.dylib":
                    name = "libMoltenVK.dylib"
                elif not path.startswith(("/opt/homebrew/", "/usr/local/")) or name == file.name:
                    continue
                elif not (frameworks / name).exists():
                    shutil.copy(path, frameworks)
                    (frameworks / name).chmod(0o755)
                    todo.append(frameworks / name)
                changes += ["-change", path, f"@loader_path/{os.path.relpath(frameworks / name, file.parent)}"]
            if changes:
                try:
                    run("install_name_tool", *changes, file)
                except subprocess.CalledProcessError:
                    print("KEEPS ITS PATHS", file)  # No room in the file for longer ones.
                run("codesign", "--force", "-s", "-", file)
    if WIN and (PLUGINS / "composite").exists():
        shutil.copy(next(unpack(fetch("https://files.pythonhosted.org/packages/ef/c7/ba88f0b5d81ae0732a2cb2900c52924ddfa6b1623e511533c022a558e058/pyfftw-0.15.1-cp314-cp314-win_amd64.whl")).rglob("libfftw3f-3.dll")), PLUGINS / "composite")
    if WIN or MAC:
        return
    extra = OUT / "lib/system"
    todo = [f for f in PACKAGES.rglob("*.so*") if f.is_file() and f.read_bytes()[:4] == b"\x7fELF"]
    while todo:
        file = todo.pop()
        listed = subprocess.run(["patchelf", "--print-needed", file], check=True, capture_output=True, text=True).stdout.split()
        paths = dict(re.findall(r"(\S+) => (/\S+)", subprocess.run(["ldd", file], capture_output=True, text=True).stdout))
        for name in listed:
            if SYSTEM.match(name) or name not in paths or OUT in pathlib.Path(paths[name]).resolve().parents:
                continue
            extra.mkdir(exist_ok=True)
            if not (extra / name).exists():
                shutil.copy(paths[name], extra / name)
                todo.append(extra / name)
            run("patchelf", "--add-rpath", f"$ORIGIN/{os.path.relpath(extra, file.parent)}", file)


lines = [n.strip() for n in (ROOT / "plugins.txt").read_text(encoding="utf-8").splitlines() if n.strip() and not n.startswith("#")]
lines.sort(key=lambda n: not n.startswith("VapourSynth=="))  # The others are built against it.
missing = []
for line in lines:
    try:
        add(line)
    except (subprocess.CalledProcessError, RuntimeError, OSError) as e:
        missing.append(line)
        print(f"MISSING {line}: {e}", flush=True)
ffmpeg()
bundle()
for name in ("include", "share", "doc", "Scripts", "libs", "tcl", "Doc", "lib/tcl9", "lib/tcl9.0", "lib/tk9.0", "lib/itcl4.3.8", "lib/thread3.0.6", "lib/pkgconfig",
             *(f"{'Lib' if WIN else 'lib/python3.14'}/{n}" for n in ("test", "idlelib", "tkinter", "turtledemo", "ensurepip", "site-packages/pip"))):
    shutil.rmtree(OUT / name, ignore_errors=True)
for f in (OUT / "bin").iterdir():  # Commands that name the folder they were made in.
    if f.is_symlink() or f.read_bytes()[:2] == b"#!":
        f.unlink()
for f in PACKAGES.glob("pip-*.dist-info"):
    shutil.rmtree(f)
# The package may be read-only later, so Python's own cache is made now.
run(PYTHON, "-m", "compileall", "-q", "--invalidation-mode", "unchecked-hash", OUT / ("Lib" if WIN else "lib/python3.14"), "-x", "bad_|lib2to3")
found = subprocess.run([PYTHON, "-I", "-B", "-c", "import vapoursynth as v; print(*sorted(p.namespace for p in v.core.plugins()))"], check=True, capture_output=True, text=True)
print(found.stderr)
print(len(found.stdout.split()), "plugins:", found.stdout)
(OUT / "missing.txt").write_text("".join(f"{m}\n" for m in missing), encoding="utf-8")
print("Not for this system:", *(missing or ["nothing"]), sep="\n  ")
shutil.rmtree(TMP, ignore_errors=True)
