<p align="center"><img src="docs/capa.jpg" alt="Prism: ilha dinâmica de vidro líquido" width="100%"></p>

<p align="center">
  <b>Prism</b> é uma ilha dinâmica para Windows, feita em Rust.<br>
  O vidro é de verdade: o que está atrás dela entorta na borda, ao vivo.
</p>

<p align="center"><img src="docs/ilha.webp" alt="A ilha abrindo o player, a busca e o timer" width="800"></p>

<p align="center"><b><a href="https://github.com/pedrovsst/prism/releases/latest/download/Prism.exe">Baixar o Prism.exe</a></b><br>Windows 10 (versão 2004 ou mais nova) e 11, 64 bits</p>

## Começar

1. Baixe e abra o arquivo. Ele não instala nada.
2. O Windows pode avisar que não conhece o programa, porque ele não tem assinatura digital. Se aparecer, clique em **Mais informações** e em **Executar assim mesmo**.
3. Passe o mouse no topo da tela e clique.

Para ela abrir junto com o Windows, ligue a opção em **Ajustes › Ilha**. Para remover, desligue essa opção, saia do Prism e apague o arquivo.

## Usar

| Faça isto | Acontece isto |
|---|---|
| Passe o mouse no topo da tela | Mostra a música, ou a hora se nada estiver tocando |
| Gire a roda do mouse em cima dela | Muda o volume |
| Clique | Abre |
| `Esc` ou clique fora | Fecha |
| Botão direito | Menu com Buscar, Temas, Ajustes e Sair |
| Arraste um arquivo até ela | Abre a bandeja |
| `Ctrl` + `Alt` + `Espaço` | Abre a busca, de qualquer lugar |
| `Ctrl` + `Tab` | Próxima aba |
| `Espaço` | Toca ou pausa, na aba Música |

## O que ela faz

<table>
  <tr>
    <td width="50%"><img src="docs/musica.jpg" alt="Aba Música"><br><b>Música.</b> Controla Spotify, navegador e outros. As cores vêm da capa, e a onda segue o grave.</td>
    <td width="50%"><img src="docs/letra.jpg" alt="Letra sincronizada"><br><b>Letra.</b> Acompanha a música. Clique numa linha para pular até ela.</td>
  </tr>
  <tr>
    <td><img src="docs/buscar.jpg" alt="Aba Buscar"><br><b>Buscar.</b> Programas, contas (<code>10% de 250</code>), timers (<code>25 min</code>), sites e comandos (<code>&gt; ipconfig</code>).</td>
    <td><img src="docs/acoes.jpg" alt="Aba Ações"><br><b>Ações.</b> Print, texto da tela, QR, pipeta, gravação com som e atalhos para os seus apps.</td>
  </tr>
  <tr>
    <td><img src="docs/copiados.jpg" alt="Aba Copiados"><br><b>Copiados.</b> Tudo o que você copiou, com busca, itens fixados e QR para o celular.</td>
    <td><img src="docs/notas.jpg" alt="Aba Notas"><br><b>Notas.</b> Tarefas e anotações que se salvam sozinhas.</td>
  </tr>
  <tr>
    <td><img src="docs/foco.jpg" alt="Aba Foco"><br><b>Foco.</b> Pomodoro com pausas, pausa longa e contagem do dia.</td>
    <td><img src="docs/assistente.jpg" alt="Aba Assistente"><br><b>Assistente.</b> Conversa com um modelo no próprio PC, pelo Ollama, ou com o Claude, usando a sua chave.</td>
  </tr>
</table>

Também tem **Volume** por programa, **Bandeja** para guardar arquivos enquanto você troca de pasta e **Sistema**, com o uso do PC.

## Temas

São 16 prontos, mais 6 espaços para os seus. Dá para ajustar cor, desfoque, curvatura da borda, arco-íris, brilho e movimento.

<table>
  <tr>
    <td align="center" width="33%"><img src="docs/tema-cristal.jpg" alt="Tema Cristal"><br>Cristal</td>
    <td align="center" width="33%"><img src="docs/tema-gelo.jpg" alt="Tema Gelo"><br>Gelo</td>
    <td align="center" width="33%"><img src="docs/tema-prisma.jpg" alt="Tema Prisma"><br>Prisma</td>
  </tr>
  <tr>
    <td align="center"><img src="docs/tema-aurora.jpg" alt="Tema Aurora"><br>Aurora</td>
    <td align="center"><img src="docs/tema-furta.jpg" alt="Tema Furta-cor"><br>Furta-cor</td>
    <td align="center"><img src="docs/tema-capa.jpg" alt="Tema Capa do álbum"><br>Capa do álbum</td>
  </tr>
</table>

<p align="center"><img src="docs/temas.jpg" alt="Galeria de temas" width="800"></p>

## Bom saber

- **Ainda em teste:** até agora só rodou em um PC, com Windows 10 e placa AMD. Se algo sair estranho no seu, me conta.
- **Prints e gravações:** a ilha não aparece neles, porque é assim que ela enxerga o que está atrás. Para mudar, use **Ajustes › Ilha › Aparecer em prints e gravações**.
- **Internet:** a letra consulta o site lrclib.net, só quando está ligada. O assistente só sai do PC se você escolher o Claude.
- **Seus dados** ficam só no seu PC, na pasta `%USERPROFILE%\.island`. A chave do Claude, se você usar, fica ali escrita sem senha: não compartilhe essa pasta.

## Compilar você mesmo

Só precisa disto quem quer mexer no código. Instale o Rust e o compilador da Microsoft, que ocupa alguns GB:

```powershell
winget install --id Rustlang.Rustup -e
```

```powershell
winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--quiet --wait --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

Abra um PowerShell novo, baixe o projeto e rode:

```powershell
git clone https://github.com/pedrovsst/prism
```

```powershell
cd prism
```

```powershell
cargo run --release
```

A primeira vez leva alguns minutos. As próximas, uns 15 segundos. O programa fica em `target\release\Prism.exe`.

Para mudar algo, saia do Prism, edite o arquivo, salve e rode o último comando de novo.

| Quero mudar | Abra |
|---|---|
| Uma aba | `src/pages/`, um arquivo por aba |
| Tamanhos, animações e avisos | `src/app.rs` |
| Temas e cores | `src/theme.rs` |
| O vidro | `src/gfx/shaders.hlsl` e `src/ui/glass.rs` |
| A conversa com o Windows (som, mídia, captura) | `src/services/` |

Outros comandos úteis:

| Comando | Para quê |
|---|---|
| `cargo test` | Roda os testes |
| `cargo clean` | Libera cerca de 1 GB. Apaga também o programa pronto |

## Créditos

© 2026 pedrovsst. A técnica da borda do vidro, os ícones e as bibliotecas têm licença livre, listadas em [CREDITOS.md](CREDITOS.md).

Projeto pessoal e independente, sem ligação com as empresas e marcas citadas aqui.
