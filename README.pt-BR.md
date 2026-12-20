# MIDI Maestro

[English](README.md) · Português (Brasil) · [Español](README.es.md)

Aplicativo de desktop que liga portas seriais, portas MIDI, portas MIDI virtuais e RTP-MIDI. Serve para copiar mensagens de uma porta para várias outras, com alterações MIDI em cada destino. Também atende dispositivos como Arduinos que enviam e recebem MIDI pela serial.

Esta é uma reimplementação independente em Rust e [egui](https://github.com/emilk/egui). Ela segue o propósito da [Hairless MIDI<->Serial Bridge](https://github.com/projectgus/hairless-midiserial), de Angus Gratton, mas **não é esse projeto** e não reutiliza o código Qt/C++ original. O original está arquivado e é distribuído sob a GNU LGPL 2.1 ou posterior.

A interface segue o idioma do sistema. Há inglês, português do Brasil e espanhol. Qualquer outro idioma cai no inglês. O menu **Idioma** pode manter o idioma do sistema ou escolher um dos três.

## O que o programa faz

- Mostra cada porta como um nó num quadro. Uma barra flutuante cria nós de serial, entrada MIDI, saída MIDI, entrada virtual, saída virtual e RTP-MIDI. Cada nó de entrada serial tem a chave que abre ou fecha aquela porta e o botão **Atualizar portas**.
- Liga uma saída a uma entrada com um cabo. A mensagem que sai de um nó é copiada para todos os nós ligados a ele.
- Aceita várias entradas e várias saídas ao mesmo tempo.
- O botão de configuração amplia o nó e mostra a porta, a taxa serial ou o endereço de rede, além da lista de alterações MIDI já existente: transpor notas em até 12 semitons, deslocar oitavas, deixar de copiar um controle como o sustain, trocar o número de um controle, trocar o canal ou bloquear um tipo de mensagem.
- As regras do nó de destino valem para o que chega nele, na ordem da lista.
- Encaminha a serial nos dois sentidos:
  - bytes da serial são montados em mensagens MIDI, inclusive com status corrente;
  - mensagens de tempo real (`0xF8`–`0xFE`) seguem na hora, mesmo no meio de outra mensagem;
  - SysEx vai até o byte `0xF7`;
  - o quadro de depuração `{0xFF, 0, 0, tamanho, texto}` do ttymidi aparece no registro e não é enviado como MIDI.
- Cria portas MIDI virtuais de entrada e de saída no Linux e no macOS. No Windows, a saída virtual é criada pelo Windows MIDI Services, no Windows 11 25H2 ou mais recente, e não depende do loopMIDI. A entrada virtual no Windows ainda pede o driver do loopMIDI (`teVirtualMIDI64.dll`). Sem esse driver, crie a porta de entrada no loopMIDI e escolha-a num nó MIDI comum.
- Abre uma sessão RTP-MIDI em cada nó. O primeiro nó usa as portas 5004 e 5005, e o seguinte usa o próximo par livre. O modo servidor aceita convites. O modo cliente informa o IP e a porta e usa **Conectar**. A porta de controle é par, e a de dados é a seguinte. **Aplicar** troca o par sem travar a janela. Esta sessão não envia diário de recuperação.
- Mostra um registro de tráfego, com opção de depurar cada mensagem MIDI.
- O menu **Transcrição** abre um piano roll separado. **Gravar** guarda na memória as mensagens das entradas abertas, com o instante, a velocidade, a duração das notas e os controles da execução. **Parar** encerra a gravação. **Iniciar** reproduz a tomada nas saídas abertas e move o cursor no piano roll. **Salvar MIDI...** grava um arquivo `.mid`.
- Guarda o grafo, as portas e as preferências.
- O menu **Arquivo** salva o mapeamento atual num arquivo JSON e abre esse arquivo em outro computador. O arquivo leva os nós, os cabos, as portas escolhidas e as alterações MIDI. O tema e as outras preferências ficam só neste computador.

O padrão da serial continua 115200, 8 bits, sem paridade, 1 bit de parada e sem controle de fluxo. No Linux, ao abrir a serial, o programa tenta ativar o modo de baixa latência do driver.

## Como compilar e executar

É preciso ter o Rust estável (1.95 ou mais recente) e as bibliotecas de desenvolvimento do sistema.

### Linux

No Debian ou Ubuntu:

```bash
sudo apt-get update
sudo apt-get install -y pkg-config libasound2-dev libudev-dev \
  libxkbcommon-dev libx11-dev libxcursor-dev libxi-dev libxrandr-dev \
  libgl1-mesa-dev libwayland-dev
```

Para acessar a porta serial, o usuário normalmente precisa estar no grupo `dialout`:

```bash
sudo usermod -aG dialout "$USER"
```

Saia e entre de novo na sessão depois desse comando.

As portas virtuais usam o sequenciador ALSA.

### Compilar

```bash
cargo build --release
cargo test
```

### Executar

```bash
cargo run --release
```

### Windows

O executável de 64 bits fica na release do repositório, no arquivo `midi-maestro.exe` ou no zip `midi-maestro-windows-x64.zip`. Não é preciso instalar o Rust para abrir o programa.

Para gerar o executável a partir do Linux:

```bash
sudo apt-get install -y gcc-mingw-w64-x86-64
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

O arquivo gerado é `target/x86_64-pc-windows-gnu/release/midi-maestro.exe`.

## Uso

1. Na barra flutuante, clique no ícone da porta que quer criar. Cada botão mostra o conector MIDI de 5 pinos, numa cor própria.
2. Clique no ícone de configuração do nó, escolha a porta e, se quiser, acrescente alterações MIDI.
3. Arraste do pino de saída de um nó até o pino de entrada de outro. O cabo copia as mensagens.
4. Em cada nó de entrada serial, escolha a porta e ligue a chave para abrir aquela serial. A chave começa desligada. **Atualizar portas**, no mesmo nó, lista de novo as portas deste computador.
5. As portas MIDI, virtuais e RTP-MIDI abrem quando o nó já tem a porta ou o endereço definido.
6. Os indicadores do nó piscam quando há tráfego.
7. Marque **Depurar mensagens MIDI** para ver cada mensagem no registro.
8. Desligue a chave do nó serial antes de gravar outro firmware no Arduino, porque o nó ocupa a porta.
9. Em **Transcrição → Piano roll...**, abra a entrada que vai tocar, clique em **Gravar**, toque e clique em **Parar**. O piano roll mostra a altura, a duração e a velocidade de cada nota. A faixa de baixo mostra expressão, modulação, pressão ou pitch bend, quando essas mensagens chegaram. **Iniciar** toca a tomada de novo. **Salvar MIDI...** abre o caminho do arquivo. **Procurar...** usa a janela de arquivos do sistema quando ela está disponível. **Salvar** grava o `.mid`.

Num nó RTP-MIDI, escolha **Servidor** para aceitar convites, ou **Cliente**, informe o IP e a porta de controle do outro computador e clique em **Conectar**. O nome do computador também vale: o cliente prefere o endereço IPv4 quando o nome tem os dois. O indicador fica amarelo enquanto espera, verde quando a sessão abre e vermelho se a porta não puder ser aberta ou se o outro lado não responder. No outro lado, use a porta de controle e a porta seguinte para os dados. O firewall dos dois computadores precisa deixar passar essas duas portas UDP.

Com dois monitores, maximizar a janela no segundo monitor mantém a janela nesse monitor.

O menu **Estilo** escolhe um tema: Padrão, Claro ou Prophet-5. Em **Temas...** dá para trocar a fonte, o tamanho do texto, o formato dos botões e as cores. O tema Prophet-5 usa chaves liga/desliga retangulares, com lâmpada âmbar. O tema escolhido fica em `settings.json`.

As preferências e o desenho do quadro ficam em `settings.json` no diretório de configuração do MIDI Maestro. Se já existir um arquivo da versão anterior, chamada serial-midi, ele é lido na primeira abertura.

Para levar o mapeamento a outro computador, use **Arquivo → Salvar mapeamento...**, informe o caminho do arquivo JSON e copie esse arquivo. No outro computador, use **Arquivo → Abrir mapeamento...**. **Procurar...** abre a janela de arquivos do sistema quando ela está disponível. Se o nome de uma porta não existir no outro computador, o programa avisa e mantém o nome salvo até você escolher outra porta.

## Licença

O código deste repositório é MIT. A Hairless MIDI<->Serial Bridge original continua sob a licença dela, a GNU LGPL 2.1 ou posterior.
