# <img src="assets/transmuta.svg" width="40" align="top" alt=""> Transmuta

Conversor de vídeo em Rust (egui), organizado como o [Hybrid](https://www.selur.de/), com motor próprio. Os ajustes vêm do
que o FFmpeg e o VapourSynth dizem de si mesmos, então cada codec e filtro instalado aparece sozinho.

    ./instalar-motor.sh ~/Applications/Hybrid/Hybrid-….AppImage   # uma vez: copia VapourSynth e plugins de terceiros
    cargo run --release -- video.mkv

- `./instalar.sh` compila e põe o programa em `~/.local/bin` e no menu de aplicativos. Rode de novo para atualizar.
- Precisa de `ffmpeg` e `ffprobe` no PATH. Só Linux; o limite de memória usa systemd.
- Tudo fica em `~/.local/share/transmuta` (fila, relatórios de erro, VapourSynth) e `~/.config/transmuta` (ajustes).
- **Tools › Usar o motor original** volta ao Hybrid, controlado pela API dele. Não abra os dois Hybrids juntos.

| Arquivo | Conteúdo |
|---|---|
| `src/native.rs` | motor próprio: ajustes, script e comandos |
| `src/motor.py` | descreve e aplica os filtros, faz a prévia |
| `src/queue.rs` | fila, em processo separado (`transmuta --fila`) |
| `src/problems.rs` | relatórios da aba Erros |
| `src/engine.rs` | motor original (Hybrid) |
| `src/model.rs`, `src/main.rs` | dados e regras; janela |

`cargo test` é rápido. `cargo test -- --ignored` converte vídeos de verdade em todos os codecs (use um `HOME` separado).
