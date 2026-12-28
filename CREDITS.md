# Credits

Transmuta is a window and an engine on top of the work of these people. Thank you all.

- **Hybrid**, by Selur: the layout of the window comes from it, and so does the set of plugins, which he collected and built.
- **SMDegrain** (Caroliano, real.finder and Dogway), **SpotLess** (StainlessS, after Didée), **daa** (Didée) and **santiag** (cretindesalpes): Avisynth scripts whose methods were written again here.
- **VapourBox**, by Stuart Cameron: the idea for several filters and for the repair of sound. No code of it is used. https://github.com/StuartCameronCode/VapourBox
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
|---|---|---|---|---|
| adaptivegrain | 0.5.0 | kageru | MIT | https://github.com/kageru/adaptivegrain |
| AddGrain |  | HolyWu | GPL-3.0 | https://github.com/HomeOfVapourSynthEvolution/VapourSynth-AddGrain |
| akarin | 1.5.0 | Akarin | LGPL-3.0-only | https://github.com/Jaded-Encoding-Thaumaturgy/akarin-vapoursynth-plugin |
| Anime4KCPP |  | TianZerL | GPL-3.0 | https://github.com/TianZerL/Anime4KCPP |
| assrender | 0.39.2 | pinterf, vadosnaprimer | not declared | https://github.com/pinterf/assrender |
| atools | 0.1.1 | ropagr | MIT | https://github.com/ropagr/VS-AudioTools |
| autolevels | 1.1.0 | Selur, frustum, Theodor Anschütz | GPL-2.0-or-later | https://github.com/Selur/AutoLevels |
| AvsInpaint |  | pinterf | GPL-2.0 | https://github.com/pinterf/AvsInpaint |
| awarp | 3.1 | HolyWu | MIT | https://github.com/HolyWu/VapourSynth-AWarp |
| awarpsharp2 | 4.3.1 | dubhater, SEt, Selur (this version) | GPL | https://github.com/Selur/vapoursynth-awarpsharp2 |
| awarpsharpmt | 3.2.0 | Selur, jpsdr | GPL-2.0-or-later | https://github.com/Selur/aWarpSharpMT |
| bestsource | 23 | Fredrik Mellbin, vapoursynth | MIT | https://github.com/vapoursynth/bestsource |
| bifrost | 4.0 | Fredrik Mellbin, dubhatervapoursynth | WTFPL | https://github.com/dubhatervapoursynth/vapoursynth-bifrost |
| bm3d | 12.0 | HomeOfVapourSynthEvolution | MIT | https://github.com/HomeOfVapourSynthEvolution/VapourSynth-BM3D |
| bm3dvk | 1.0.0 | myrsloik | GPL-3.0-or-later | https://github.com/myrsloik/Vapoursynth-BM3Dvk |
| bm3dvk2 | 3.0 | HolyWu | GPL-3.0-or-later | https://github.com/HolyWu/VapourSynth-bm3dvk2 |
| bore | 1.0.1 | noizuy, OpusGang | GPL-3.0 | https://github.com/OpusGang/bore |
| bwdif | 5.1 | HomeOfVapourSynthEvolution | LGPL-3.0-or-later | https://github.com/HomeOfVapourSynthEvolution/VapourSynth-Bwdif |
| cas | 3.0 | HolyWu | MIT | https://github.com/HolyWu/VapourSynth-CAS |
| cdef | 1.0.0.post1 | Akatsumekusa | MIT License | https://github.com/Akatmks/vapoursynth-cdef |
| composite | 3 | ifb | GPL-3.0-or-later | https://github.com/ifb/vapoursynth-composite |
| cranexpr | 0.14.0 | sgt0 | Apache-2.0 | https://github.com/sgt0/cranexpr |
| d2vsource | 1.4 | Fredrik Mellbin, dwbuiten | LGPL-2.1-or-later | https://github.com/dwbuiten/d2vsource |
| dctfilter | 3.2 | HomeOfVapourSynthEvolution | MIT | https://github.com/HomeOfVapourSynthEvolution/VapourSynth-DCTFilter |
| deblock | 9.0 | HomeOfVapourSynthEvolution | GPL-2.0-or-later | https://github.com/HomeOfVapourSynthEvolution/VapourSynth-Deblock |
| deblockpp7 | 5.1.1 | HolyWu | GPL-3.0 | https://github.com/HomeOfVapourSynthEvolution/VapourSynth-DeblockPP7 |
| decross | 3 | cantabile, dubhatervapoursynth | GPL-2.0-or-later | https://github.com/dubhatervapoursynth/vapoursynth-decross |
| dedot | 4.0 | Fredrik Mellbin, dubhatervapoursynth | GPL-2.0-only | https://github.com/dubhatervapoursynth/vapoursynth-dedot |
| deen | 1.0.1 | Selur, Marc FD | MIT | https://github.com/Selur/Deen |
| deflicker | 0.7.0 | Selur, Fizick, pinterf | GPL-2.0-or-later | https://github.com/Selur/Deflicker |
| defreq | 1.0.0 | Selur, Kraz3yIvan | GPL-2.0-or-later | https://github.com/Selur/DeFreqPlus |
| descale | 12 | Jaded Encoding Thaumaturgy | MIT | https://github.com/Jaded-Encoding-Thaumaturgy/vapoursynth-descale |
| descratch | 4.0 | Fredrik Mellbin, vapoursynth | GPL-2.0 | https://github.com/vapoursynth/descratch |
| despot | 3.7.0 | Selur, vapoursynth/despot | GPL-2.0-only | https://github.com/Selur/despot |
| dfttest2_cpu | 11.2.0 | WolframRhodium, Ichunjo | GPL-2.0-or-later | https://github.com/Ichunjo/vs-dfttest2 |
| dotkill | 4.0 | Fredrik Mellbin | MIT | https://github.com/myrsloik/DotKill |
| dpid | 8.1.1 | WolframRhodium, Nicolas Weber, Sandra C. Amend | BSD-3-Clause | https://github.com/WolframRhodium/VapourSynth-dpid |
| dust | 1.0.0 | Selur, schpuppa-art, Steady | MIT | https://github.com/Selur/Dust |
| edgefixer | 3.0 | Fredrik Mellbin, sekrit-twc | WTFPL | https://github.com/sekrit-twc/EdgeFixer |
| edgemasks | 5.0 | HolyWu | Apache-2.0 AND MIT | https://github.com/HolyWu/VapourSynth-EdgeMasks |
| eedi2 | 9.0.2 | HolyWu, Selur (this version) | GPL-2.0 | https://github.com/Selur/VapourSynth-EEDI2 |
| eedi3 | 10.0 | HomeOfVapourSynthEvolution | GPL-2.0-or-later | https://github.com/HomeOfVapourSynthEvolution/VapourSynth-EEDI3 |
| eedi3vk2 | 1.0 | HolyWu | GPL-3.0-or-later | https://github.com/HolyWu/VapourSynth-eedi3vk2 |
| exblend | 2.1.1 | Selur, StainlessS | GPL-2.0-or-later | https://github.com/Selur/ExBlend |
| feel | 1.4.0 | TheFeelTrain | MIT | https://github.com/TheFeelTrain/vapoursynth-feel |
| ffms2 | 5.4.0 | Derek Buitenhuis, FFMS | MIT | https://github.com/FFMS/ffms2/ |
| fillborders | 5.0 | Fredrik Mellbin, dubhatervapoursynth | WTFPL | https://github.com/dubhatervapoursynth/vapoursynth-fillborders |
| fmtconv | 31.1 | Laurent de Soras | WTFPL | https://gitlab.com/EleonoreMizo/fmtconv |
| frfun7 | 1.1 | dubhater, Selur (this version) | GPL | https://github.com/Selur/vapoursynth-frfun7 |
| ftf | 6.1.1 | IFeelBloated | GPL-3.0 | https://github.com/IFeelBloated/Fix-Telecined-Fades |
| grwrld | 1.0.4 | Asd-g | GPL-3.0 | https://github.com/Asd-g/AviSynthPlus-grayworld |
| hqdn3d | 1.1.2 | Hinterwaeldlers, Selur (this version) | GPL | https://github.com/Selur/vapoursynth-hqdn3d |
| hysteresis | 1.5.0 | sgt0 | MIT | https://github.com/sgt0/vapoursynth-hysteresis |
| interlace | 4 | ifb | LGPL-2.1-or-later | https://github.com/ifb/vapoursynth-interlace |
| iscombed | 2.1 | HolyWu | GPL-3.0-or-later | https://github.com/HolyWu/VapourSynth-IsCombed |
| jetpytools | 3.2.0 | Jaded Encoding Thaumaturgy | MIT | https://github.com/Jaded-Encoding-Thaumaturgy/jetpytools |
| knlmeanscl | 1.3 | Edoardo Brunetti | GPL-3.0-or-later | https://github.com/Jaded-Encoding-Thaumaturgy/vapoursynth-knlmeanscl |
| knlmeansvk | 2.0 | Edoardo Brunetti | GPL-3.0-or-later | https://github.com/Jaded-Encoding-Thaumaturgy/vapoursynth-knlmeansvk |
| lghost | 1.1.1 | HolyWu | GPL-3.0 | https://github.com/HomeOfVapourSynthEvolution/VapourSynth-LGhost |
| lsmas | 1310.0.0.0 | HomeOfAviSynthPlusEvolution | ISC AND LGPL-2.1-or-later | https://github.com/HomeOfAviSynthPlusEvolution/L-SMASH-Works |
| mvtools | 29 | dubhatervapoursynth | GPL-2.0 | https://github.com/dubhatervapoursynth/vapoursynth-mvtools |
| mvutensils | 10 | myrsloik | GPL-2.0 | https://github.com/myrsloik/mvutensils |
| mvutensilsvk | 1 | myrsloik | GPL-2.0 | https://github.com/myrsloik/mvutensilsvk |
| neo-fft |  | HomeOfAviSynthPlusEvolution | GPL-2.0 | https://github.com/HomeOfAviSynthPlusEvolution/neo-fft |
| neo-minideen | 1.2.1 | dubhater, HomeOfAviSynthPlusEvolution | ISC License | https://github.com/HomeOfAviSynthPlusEvolution/MiniDeen |
| neo-smo |  | HomeOfAviSynthPlusEvolution | GPL-2.0 | https://github.com/HomeOfAviSynthPlusEvolution/neo-smo |
| neo-vague-denoiser | 1.0.2 | HomeOfAviSynthPlusEvolution | GPL-2.0 | https://github.com/HomeOfAviSynthPlusEvolution/neo_Vague_Denoiser |
| nlm-ispc | 4.1 | WolframRhodium, Ichunjo | GPL-3.0-or-later | https://github.com/Ichunjo/vapoursynth-nlm-ispc |
| nnedi3vk | 1.0 | HolyWu | GPL-3.0-or-later | https://github.com/HolyWu/VapourSynth-nnedi3vk |
| numpy | 2.5.5 | Travis E. Oliphant et al. | BSD-3-Clause AND 0BSD AND MIT AND Zlib AND CC0-1.0 | https://numpy.org |
| nvidia-cuda-nvrtc | 13.5.37 | Nvidia CUDA Installer Team | NVIDIA (redistributable) | https://developer.nvidia.com/cuda-zone |
| open-svpflow | 0.1.3 | z1xus | Apache-2.0 | https://smoothie.z1x.us |
| oxidctf | 0.1.0 | sgt0 | MPL-2.0 | https://github.com/sgt0/oxidctf |
| psutil | 7.2.2 | Giampaolo Rodola | BSD-3-Clause | https://github.com/giampaolo/psutil |
| Pygments | 2.21.0 | Georg Brandl | BSD-2-Clause | https://pygments.org |
| readmpls | 7.0 | HolyWu | LGPL-3.0-or-later | https://github.com/HolyWu/VapourSynth-ReadMpls |
| realcugan-ncnn-vulkan | 1.1.2 | Kiyamou, nihui, bilibili, Selur (this version) | MIT License | https://github.com/Selur/VapourSynth-RealCUGAN-ncnn-Vulkan |
| realsr-ncnn-vulkan | 1.1.2 | Kiyamou, nihui, Selur (this version) | MIT License | https://github.com/Selur/VapourSynth-RealSR-ncnn-Vulkan |
| reduceflicker | 1.0.3 | chikuzen, Selur (this version) | LGPL | https://github.com/Selur/ReduceFlicker |
| remapframes | 1.1.1 | Irrational Encoding Wizardry, Selur (this version) | BSD 2-Clause License | https://github.com/Selur/Vapoursynth-RemapFrames |
| RemoveDirt |  | pinterf | GPL-2.0 | https://github.com/pinterf/RemoveDirt |
| resize2 | 0.5.1 | Jaded-Encoding-Thaumaturgy | LGPL-2.1 | https://github.com/Jaded-Encoding-Thaumaturgy/vapoursynth-resize2 |
| retinex | 5.4.0 | mawen1250, Selur (this version) | GPL-3.0 | https://github.com/Selur/VapourSynth-Retinex-api4 |
| rich | 15.0.0 | Will McGugan | MIT | https://rich.readthedocs.io/en/latest/ |
| sangnom | 45.0 | Fredrik Mellbin, dubhatervapoursynth | GPL-2.0 | https://github.com/dubhatervapoursynth/vapoursynth-sangnom |
| scenechange | 0.5.1 | Andrew Udvare, Tatsh | LGPL-2.1-or-later | https://github.com/Tatsh/scenechange |
| scxvid | 3.0 | Fredrik Mellbin, dubhatervapoursynth | GPL-2.0 | https://github.com/dubhatervapoursynth/vapoursynth-scxvid |
| smoothuv | 1.1.1 | dubhater | GPL | https://github.com/dubhatervapoursynth/vapoursynth-smoothuv |
| sneedif | 4.3 | Setsugen no ao | WTFPL AND GPL-3.0-or-later AND BSD-3-Clause | https://github.com/Jaded-Encoding-Thaumaturgy/vapoursynth-SNEEDIF |
| srmd-ncnn-vulkan | 1.1.1 | Kiyamou, nihui, Selur (this version) | MIT License | https://github.com/Selur/VapourSynth-SRMD-ncnn-Vulkan |
| subtext | 7.0 | Fredrik Mellbin, vapoursynth | MIT | https://github.com/vapoursynth/subtext |
| TCanny |  | HolyWu | GPL-3.0 | https://github.com/HomeOfVapourSynthEvolution/VapourSynth-TCanny |
| TCannyX |  | AmusementClub | GPL-3.0 | https://github.com/AmusementClub/vapoursynth-tcannyx |
| timecube | 5.0 | Fredrik Mellbin, sekrit-twc | WTFPL | https://github.com/sekrit-twc/timecube |
| tivtc | 4 | Fredrik Mellbin, dubhatervapoursynth | GPL-2.0 | https://github.com/dubhatervapoursynth/vapoursynth-tivtc |
| typing_extensions | 4.16.0 | Guido van Rossum, Jukka Lehtosalo, Łukasz Langa, Michael Lee, python | PSF-2.0 | https://github.com/python/typing_extensions |
| VapourSynth | 82 | Fredrik Mellbin | LGPL-2.1-or-later | https://www.vapoursynth.com/ |
| vcm | 1.0.2 | vcmohan, Selur (this version) | GPL | https://github.com/Selur/vcm |
| vfrtocfr | 1.1.0 | Irrational Encoding Wizardry | BSD 3-Clause License | https://github.com/Irrational-Encoding-Wizardry/Vapoursynth-VFRToCFR |
| vinverse | 0.9.6 | Asd-g | MIT | https://github.com/Asd-g/vinverse |
| vivtc | 2.0 | Fredrik Mellbin, vapoursynth | MIT | https://github.com/vapoursynth/vivtc |
| vs-placebo | 2.0.5 | Lypheo, sgt0 | LGPL-2.1 | https://github.com/Lypheo/vs-placebo |
| vsavd | 0.6.1 | ChillFish8 | Apache-2.0 | https://github.com/ChillFish8/av-denoise |
| vsjetpack | 3.1.0.dev9+g4b341e98 | Jaded Encoding Thaumaturgy | MIT | https://jaded-encoding-thaumaturgy.github.io/vs-jetpack/ |
| vsnoise | 1.3 | wwww-wwww | GPL-3.0 | https://github.com/wwww-wwww/vs-noise |
| vszip | 24.0.0 | dnjulek | MIT | https://github.com/dnjulek/vapoursynth-zip |
| vszipcl | 1.2.0 | dnjulek | MIT | https://github.com/dnjulek/vapoursynth-zip |
| vszipcu | 1.2.0 | dnjulek | MIT | https://github.com/dnjulek/vapoursynth-zip |
| zit | 1.5.0 | theChaosCoder | GPL-2.0-or-later | https://github.com/theChaosCoder/vapoursynth-it |
| znedi3 | 3.3 | Fredrik Mellbin, sekrit-twc | GPL-2.0 | https://github.com/sekrit-twc/znedi3 |
| zsmooth | 0.20.1 | adworacz | MIT | https://github.com/adworacz/zsmooth |
