<p align="center"><img src="docs/capa.jpg" alt="Prism" width="100%"></p>

Oi! O **Prism** é o meu jeito de deixar o Windows bonito sem deixar ele pesado.

Começou pequeno: eu queria uma ilha dinâmica, igual à do iPhone, para controlar a música. Aí um amigo viu e perguntou por que eu não fazia logo o resto do Windows. Então agora tem também um Dock, um menu Iniciar, um Alt+Tab e umas arrumações na área de trabalho, tudo em Rust e tudo de vidro. O vidro é de verdade: o que está atrás entorta na borda, ao vivo.

<p align="center"><img src="docs/menu.jpg" alt="Menu Iniciar de vidro aberto acima do Dock, com um pôr do sol ao fundo" width="850"></p>

<p align="center"><b><a href="https://github.com/pedrovsst/prism/releases/latest/download/Instalar-Prism.exe">Baixar o Prism</a></b><br>Windows 10 (versão 2004 ou mais nova) e 11, 64 bits</p>

## Como começar

1. Baixe e abra o **Instalar-Prism.exe**. O Windows pode reclamar que não conhece o programa, porque eu não pago assinatura digital. Clique em **Mais informações** e em **Executar assim mesmo**.
2. Clique em **Instalar**.
3. No **Prism Central**, ligue o que quiser: a **Ilha**, o **Dock e menu**, ou os dois.

**Já tem uma versão antiga?** O instalador acha e pergunta o que fazer:

- **Atualizar:** troca pela nova e mantém suas configurações.
- **Começar do zero:** manda a antiga e as configurações para a Lixeira e instala limpo.
- **Remover:** tira o Prism do PC.

Prefere sem instalar? Tem o [Prism.zip](https://github.com/pedrovsst/prism/releases/latest/download/Prism.zip), é só extrair e abrir o `PrismCentral.exe`. Quer só a ilha? Então basta o [Prism.exe](https://github.com/pedrovsst/prism/releases/latest/download/Prism.exe).

> **Não se assuste:** com o Dock ligado, a barra do Windows some, porque ele fica no lugar dela. Ela volta quando você desliga o Dock no Prism Central. Se algo travar e ela não voltar, rode `PrismShell.exe --restaurar`.

## O Dock

Os ícones crescem embaixo do mouse, e ele pode se esconder sozinho quando você não está usando.

<p align="center"><img src="docs/dock.jpg" alt="Dock com um ícone crescendo embaixo do ponteiro" width="850"></p>

Dá para arrastar quase tudo. Solte um arquivo em cima de um programa para abrir com ele, numa pasta para guardar, ou na Lixeira. Entre dois ícones, ele fica fixado ali.

<p align="center"><img src="docs/arquivo.jpg" alt="Arquivo sendo solto em cima do ícone Notas, com o aviso Abrir com Notas" width="850"></p>

E no modo de edição você muda a ordem, o nome, o ícone e põe divisórias.

<p align="center"><img src="docs/editar.jpg" alt="Dock no modo de edição, com botões de remover em cada ícone" width="850"></p>

## O menu Iniciar

É só apertar a tecla Windows, e o Dock sobe junto. Digite para buscar: ele ignora acento e entende iniciais, então `vsc` acha o Visual Studio Code. Win+E, Win+R e os outros atalhos continuam como sempre.

## O Alt+Tab

As janelas aparecem ao vivo. O X fecha uma sem sair do painel, e um toque rápido troca direto, sem nada piscar na tela.

<p align="center"><img src="docs/alttab.jpg" alt="Painel do Alt+Tab com cinco janelas ao vivo" width="850"></p>

## A ilha

Fica quietinha no topo da tela até você precisar.

<p align="center"><img src="docs/ilha.webp" alt="A ilha abrindo o player, a busca e o timer" width="800"></p>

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

Também tem volume por programa, uma bandeja para guardar arquivos enquanto você troca de pasta e o uso do PC. Com o Dock ligado, ela mostra a hora, a rede, o volume e a bateria.

<details>
<summary><b>Atalhos da ilha</b></summary>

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

</details>

## Deixe do seu jeito

O Prism Central junta as opções do Dock, do menu e das janelas. São 9 temas de vidro, e dá para mexer em cor, desfoque, curvatura, tamanho e animações. Tudo muda na hora, com você olhando.

<p align="center"><img src="docs/central.jpg" alt="Prism Central com os ajustes do vidro" width="700"></p>

Ele também cuida da área de trabalho: muda o tamanho dos ícones, esconde os nomes e a setinha dos atalhos, e devolve cada ícone ao lugar quando o Windows bagunça tudo.

A ilha tem os ajustes dela lá dentro, com 16 temas prontos e mais 6 espaços para os seus:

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

## E pesa?

O Dock com o menu usa uns 10 MB de memória no meu PC. A ilha é mais gordinha, porque desenha com a placa de vídeo.

Eu jogo bastante, então fiz questão disto: com um jogo em tela cheia, o Dock some, para de copiar a tela e para de escutar o teclado.

## Antes de usar, bom saber

- **Só testei no meu PC**, com Windows 10 e placa AMD. No Windows 11 deve abrir, mas ainda não vi. Se algo sair estranho no seu, [me conta](https://github.com/pedrovsst/prism/issues).
- **Não aparece em prints nem gravações.** É assim que o vidro enxerga o que está atrás. Na ilha dá para mudar, em **Ajustes › Ilha**.
- **Nada é injetado no Windows.** Por isso é mais seguro, mas também não muda tudo: os cantos das janelas, por exemplo, continuam retos no Windows 10.
- **Esconder a setinha dos atalhos** pede permissão de administrador e vale para o PC inteiro.
- **Internet:** só a letra da música, que vem do lrclib.net, e o assistente, se você escolher o Claude.
- **Seus dados ficam no seu PC**, nas pastas `.island` e `.prism` do seu usuário. A chave do Claude, se você usar, fica ali sem senha, então não compartilhe essas pastas.

**Para remover:** abra o instalador de novo e escolha **Remover**, ou use a lista de aplicativos do Windows. Se você usou o `Prism.zip`, traga a setinha de volta, se tiver escondido, desligue tudo no Prism Central, inclusive **Abrir com o Windows**, e apague a pasta.

## Quer mexer no código?

Fique à vontade para fuçar. Você precisa do Rust e do compilador da Microsoft, que ocupa alguns GB:

```powershell
winget install --id Rustlang.Rustup -e
```

```powershell
winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--quiet --wait --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

Num PowerShell novo:

```powershell
git clone https://github.com/pedrovsst/prism
```

```powershell
cd prism
```

A ilha:

```powershell
cargo run --release
```

O Dock, o menu e o Prism Central moram na pasta [`shell`](shell):

```powershell
cargo build --release --manifest-path shell/Cargo.toml
```

A primeira vez demora alguns minutos. Vá pegar um café.

| Quero mudar | Abra |
|---|---|
| Uma aba da ilha | `src/pages/` |
| Tamanhos e animações da ilha | `src/app.rs` |
| Temas da ilha | `src/theme.rs` |
| O Dock | `shell/src/dock.rs` |
| O menu Iniciar | `shell/src/launcher.rs` |
| O Alt+Tab | `shell/src/switcher.rs` |
| O vidro do Dock e do menu | `shell/src/glass.rs` |
| O Prism Central | `shell/src/central.rs` |

## Créditos

Feito por [pedrovsst](https://github.com/pedrovsst), 2026. A técnica da borda do vidro, os ícones e as bibliotecas têm licença livre, listadas em [CREDITOS.md](CREDITOS.md). Os programas, músicas e textos das fotos são inventados.

É um projeto pessoal, sem ligação com as empresas e marcas citadas aqui.
