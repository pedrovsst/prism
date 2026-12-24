# Ilha

Ilha dinâmica para Windows 10 e 11, em Rust, com vidro líquido de verdade: a tela atrás dela é
capturada ao vivo na placa de vídeo e entorta na borda do vidro.

## Usar

```powershell
cargo run --release
```

- Mouse no topo da tela: mostra a música. Roda do mouse: volume.
- Clique: abre. `Esc` ou clique fora: fecha. Botão direito: menu.
- `Ctrl + Alt + Espaço`: busca, de qualquer lugar.
- `Ctrl + Tab`: próxima aba.

## O que tem

Música com letra, busca de programas (com contas, timers e comandos), ações (print, texto da tela,
QR, pipeta, gravação), volume por app, copiados, bandeja de arquivos, notas e tarefas, foco, uso do
PC, assistente de IA e temas.

## Onde fica cada coisa

| Pasta | Conteúdo |
|---|---|
| `src/app.rs` | Forma, animações, abas e avisos |
| `src/pages/` | Uma aba por arquivo |
| `src/services/` | Conversa com o Windows: mídia, som, captura, gravação |
| `src/gfx/` | Direct3D, captura do fundo e o shader do vidro |
| `src/theme.rs` | Temas, cores e fontes |

Configurações e notas ficam em `%USERPROFILE%\.island`, fora deste repositório.
Testes: `cargo test`. Créditos em [CREDITOS.md](CREDITOS.md).
