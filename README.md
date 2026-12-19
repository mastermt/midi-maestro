# Ponte Serial MIDI

Aplicativo de desktop que liga uma porta serial a portas MIDI. Serve para dispositivos como Arduinos enviarem e receberem MIDI pela serial.

Esta é uma reimplementação independente em Rust e [egui](https://github.com/emilk/egui). Ela segue o propósito da [Hairless MIDI<->Serial Bridge](https://github.com/projectgus/hairless-midiserial), de Angus Gratton, mas **não é esse projeto** e não reutiliza o código Qt/C++ original. O original está arquivado e é distribuído sob a GNU LGPL 2.1 ou posterior.

## O que o programa faz

- Lista portas seriais e permite abrir ou fechar a porta.
- Escolhe a taxa em baud. O padrão é 115200, 8 bits, sem paridade, 1 bit de parada e sem controle de fluxo.
- Escolhe uma porta MIDI de entrada e até 16 portas de saída.
- Em cada saída, uma lista de regras pode ser combinada: transpor notas em até 12 semitons, deslocar oitavas, deixar de copiar um controle como o sustain, trocar o número de um controle, trocar o canal ou bloquear um tipo de mensagem.
- Encaminha nos dois sentidos:
  - bytes da serial são montados em mensagens MIDI, inclusive com status corrente;
  - mensagens de tempo real (`0xF8`–`0xFE`) seguem na hora, mesmo no meio de outra mensagem;
  - SysEx vai até o byte `0xF7`;
  - o quadro de depuração `{0xFF, 0, 0, tamanho, texto}` do ttymidi aparece no registro e não é enviado como MIDI;
  - mensagens MIDI recebidas são escritas de volta na serial.
- Mostra um registro de tráfego, com opção de depurar cada mensagem MIDI.
- Guarda a última seleção de portas, a configuração serial e as preferências de depuração.

No Linux, ao abrir a serial, o programa tenta ativar o modo de baixa latência do driver, no mesmo espírito da ponte original.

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

O executável de 64 bits fica na release do repositório, no arquivo `serial-midi.exe` ou no zip `serial-midi-windows-x64.zip`. Não é preciso instalar o Rust para abrir o programa.

Para gerar o executável a partir do Linux:

```bash
sudo apt-get install -y gcc-mingw-w64-x86-64
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

O arquivo gerado é `target/x86_64-pc-windows-gnu/release/serial-midi.exe`.

## Uso

1. Conecte o dispositivo serial.
2. Escolha a porta serial, a taxa em baud e as portas MIDI.
3. Marque **Ponte serial ↔ MIDI ligada**, ou use **Abrir**.
4. No software de música, selecione as portas MIDI correspondentes.
5. Os indicadores piscam quando há tráfego serial ou MIDI.
6. Marque **Depurar mensagens MIDI** para ver cada mensagem no registro.
7. Use **Fechar** antes de gravar outro firmware no Arduino, porque a ponte ocupa a porta serial.

No Windows, use uma porta MIDI virtual, como a criada pelo loopMIDI, se o outro programa não expuser uma porta própria.

As preferências ficam em um arquivo `settings.json` no diretório de configuração do usuário.

## Licença

O código deste repositório é MIT. A Hairless MIDI<->Serial Bridge original continua sob a licença dela, a GNU LGPL 2.1 ou posterior.
