# <img src="assets/transmuta.svg" width="40" align="top" alt=""> Transmuta

Conversor de vídeo em Rust (egui), organizado como o [Hybrid](https://www.selur.de/), com motor próprio. Os ajustes vêm do
que o FFmpeg e o VapourSynth dizem de si mesmos, então cada codec e filtro instalado aparece sozinho.

    ./instalar.sh

Isso põe o programa em `~/.local/bin` e no menu de aplicativos, já com o VapourSynth e os 107 plugins. Rode de novo para atualizar.

- **Pelo pacote** (cerca de 500 MB, feito por `pacote.sh`): extraia e rode `instalar.sh`. Não precisa compilar nada.
- **Pelo repositório:** o mesmo comando compila (precisa do Rust) e usa os plugins já instalados. Num computador novo, instale o pacote primeiro.
- Arraste um vídeo para a janela para abri-lo. Isso usa o X11 (no Wayland, pelo XWayland).
- Precisa de `ffmpeg` e `ffprobe` no PATH. Só Linux x86_64; o limite de memória usa systemd.
- Tudo fica em `~/.local/share/transmuta` (fila, relatórios de erro, VapourSynth) e `~/.config/transmuta` (ajustes).
- **Tools › Use the original engine** volta ao Hybrid, controlado pela API dele. Não abra os dois Hybrids juntos.

| Arquivo | Conteúdo |
|---|---|
| `src/native.rs` | motor próprio: ajustes, script e comandos |
| `src/motor.py` | descreve e aplica os filtros, faz a prévia |
| `src/limits.txt` | limites que os próprios plugins informam, para os sliders |
| `src/queue.rs` | fila, em processo separado (`transmuta --fila`) |
| `src/problems.rs` | relatórios da aba Errors |
| `src/engine.rs` | motor original (Hybrid) |
| `src/preview.rs` | prévia: tocar, comparar, zoom, janela separada |
| `src/model.rs`, `src/main.rs` | dados e regras; janela |

`cargo test` é rápido. `cargo test -- --ignored` converte vídeos de verdade em todos os codecs (use um `HOME` separado).

`pacote.sh` monta o pacote em `target/`. `creditos.py` gera [CREDITOS.md](CREDITOS.md) a partir dos plugins instalados e para se algum estiver sem crédito.

## Créditos

A organização da janela vem do Hybrid, de Selur, que também reuniu e compilou os plugins. Autores e licenças de cada um: [CREDITOS.md](CREDITOS.md).
