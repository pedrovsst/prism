# Dock, menu Iniciar e Prism Central

Esta pasta é um projeto Rust à parte da ilha, que mora na raiz do repositório. O que cada coisa faz está na [página principal](../README.md).

- **Prism Central** (`PrismCentral.exe`): o app principal. Liga, desliga e configura as extensões.
- **Prism Shell** (`PrismShell.exe`): extensão com Dock, menu Iniciar, Alt+Tab, pastas transparentes e os cuidados com a área de trabalho.
- **Instalador** (`Instalar.exe`): instala, atualiza, começa do zero ou remove. Os programas vão dentro dele: `Instalar.exe --empacotar Instalar-Prism.exe PrismCentral.exe PrismShell.exe Prism.exe`.

Rust e Win32 puro. Quem desenha é o processador, para gastar pouca memória. Compilar: `cargo build --release`. Testar: `cargo test`.

Alguns testes mexem em janelas, no teclado ou na tela. Eles só rodam com `cargo test -- --ignored`, sem jogo aberto.

Se a barra do Windows sumir depois de uma queda: `PrismShell.exe --restaurar`.

## Testar sem mostrar nada na tela

Com a versão de teste (`cargo build`), estas variáveis passam por todas as peças sem abrir janela, escutar o teclado ou copiar a tela:

| Variável | Para que serve |
|---|---|
| `PRISM_CASA` | Pasta de configurações separada, com uma `.prism` dentro |
| `PRISM_SHELL_FUNDO` | Imagem `.bmp` de 32 bits, do tamanho da tela, que faz o papel dela |
| `PRISM_SHELL_FOTO` | Pasta onde ficam as fotos de cada peça |
| `PRISM_VITRINE` | Pasta com ícones `.png` inventados: tira as fotos da página do projeto (opcional) |
| `PRISM_SHELL_PARTE` | Só estas partes do roteiro, separadas por vírgula (opcional) |

`PRISM_SONDA=pasta` funciona no programa instalado: grava onde está cada ícone (`onde.txt`) e a duração de cada quadro (`ritmo.txt`), para medir a fluidez no monitor.
