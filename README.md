# MIDI Maestro

English · [Português (Brasil)](README.pt-BR.md) · [Español](README.es.md)

Desktop app that connects serial ports, MIDI ports, virtual MIDI ports, and RTP-MIDI. It copies messages from one port to several others, with MIDI changes on each destination. It also serves devices such as Arduinos that send and receive MIDI over serial.

This is an independent reimplementation in Rust and [egui](https://github.com/emilk/egui). It follows the purpose of [Hairless MIDI<->Serial Bridge](https://github.com/projectgus/hairless-midiserial) by Angus Gratton, but **it is not that project** and it does not reuse the original Qt/C++ code. The original is archived and distributed under the GNU LGPL 2.1 or later.

The interface follows the operating system language. English, Brazilian Portuguese, and Spanish are supported. Any other language falls back to English. The **Language** menu can keep the system language or choose one of the three.

## What the program does

- Shows each port as a node on a canvas. A floating bar creates serial, MIDI input, MIDI output, virtual input, virtual output, and RTP-MIDI nodes. Each serial input node has the switch that opens or closes that port and the **Refresh ports** button.
- Connects an output to an input with a cable. A message that leaves a node is copied to every node wired to it.
- Accepts several inputs and several outputs at the same time.
- The settings button expands the node and shows the port, the serial baud rate or the network address, plus the list of MIDI changes already available: transpose notes by up to 12 semitones, shift octaves, stop copying a controller such as sustain, change a controller number, change the channel, or block a message type.
- The rules on the destination node apply to what arrives there, in list order.
- Forwards serial in both directions:
  - serial bytes are assembled into MIDI messages, including running status;
  - realtime messages (`0xF8`–`0xFE`) go out immediately, even in the middle of another message;
  - SysEx continues until the `0xF7` byte;
  - the ttymidi debug frame `{0xFF, 0, 0, length, text}` appears in the log and is not sent as MIDI.
- Creates virtual MIDI input and output ports on Linux and macOS. On Windows, virtual output is created by Windows MIDI Services, on Windows 11 25H2 or later, and does not depend on loopMIDI. Virtual input on Windows still asks for the loopMIDI driver (`teVirtualMIDI64.dll`). Without that driver, create the input port in loopMIDI and choose it on a regular MIDI node.
- Opens an RTP-MIDI session on each node. The first node uses ports 5004 and 5005, and the next node uses the next free pair. Server mode accepts invitations. Client mode takes the IP and port and uses **Connect**. The control port is even, and the data port is the next one. **Apply** changes the pair without freezing the window. This session does not send a recovery journal.
- Shows a traffic log, with an option to debug each MIDI message.
- The **Transcription** menu opens a separate piano roll. **Record** keeps in memory the messages from the open inputs, with time, velocity, note duration, and the performance controls. **Stop** ends the recording. **Start** plays the take on the open outputs and moves the cursor on the piano roll. **Save MIDI...** writes a `.mid` file.
- Keeps the graph, the ports, and the preferences.
- The **File** menu saves the current mapping in a JSON file and opens that file on another computer. The file carries the nodes, the cables, the chosen ports, and the MIDI changes. The theme and the other preferences stay on this computer.

The serial default remains 115200, 8 bits, no parity, 1 stop bit, and no flow control. On Linux, when it opens the serial port, the program tries to turn on the driver's low-latency mode.

## How to build and run

You need stable Rust (1.95 or later) and the system development libraries.

### Linux

On Debian or Ubuntu:

```bash
sudo apt-get update
sudo apt-get install -y pkg-config libasound2-dev libudev-dev \
  libxkbcommon-dev libx11-dev libxcursor-dev libxi-dev libxrandr-dev \
  libgl1-mesa-dev libwayland-dev
```

To access the serial port, the user usually needs to be in the `dialout` group:

```bash
sudo usermod -aG dialout "$USER"
```

Log out and back in after that command.

Virtual ports use the ALSA sequencer.

### Build

```bash
cargo build --release
cargo test
```

### Run

```bash
cargo run --release
```

### Windows

The 64-bit executable is on the repository release, in the file `midi-maestro.exe` or in the zip `midi-maestro-windows-x64.zip`. Rust is not required to open the program.

To build the executable from Linux:

```bash
sudo apt-get install -y gcc-mingw-w64-x86-64
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

The generated file is `target/x86_64-pc-windows-gnu/release/midi-maestro.exe`.

## Use

1. On the floating bar, click the icon of the port you want to create. Each button shows the 5-pin MIDI connector in its own color.
2. Click the node settings icon, choose the port and, if you want, add MIDI changes.
3. Drag from the output pin of one node to the input pin of another. The cable copies the messages.
4. On each serial input node, choose the port and turn on the switch to open that serial port. The switch starts off. **Refresh ports**, on the same node, lists this computer's ports again.
5. MIDI, virtual, and RTP-MIDI ports open once the node already has the port or the address set.
6. The node lights blink when there is traffic.
7. Check **Debug MIDI messages** to see each message in the log.
8. Turn off the serial node switch before flashing other firmware to the Arduino, because the node holds the port.
9. In **Transcription → Piano roll...**, open the input that will play, click **Record**, play, and click **Stop**. The piano roll shows the pitch, duration, and velocity of each note. The lower strip shows expression, modulation, pressure, or pitch bend when those messages arrived. **Start** plays the take again. **Save MIDI...** opens the file path. **Browse...** uses the system file window when it is available. **Save** writes the `.mid`.

On an RTP-MIDI node, choose **Server** to accept invitations, or **Client**, enter the IP and control port of the other computer, and click **Connect**. A computer name also works: the client prefers the IPv4 address when the name has both. The indicator is yellow while it waits, green when the session opens, and red if the port cannot be opened or the other side does not answer. On the other side, use the control port and the next port for data. The firewall on both computers needs to let those two UDP ports through.

With two monitors, maximizing the window on the second monitor keeps the window on that monitor.

The **Style** menu chooses a theme: Default, Light, or Prophet-5. In **Themes...** you can change the font, the text size, the button shape, and the colors. The Prophet-5 theme uses rectangular on/off switches with an amber lamp. The chosen theme stays in `settings.json`.

Preferences and the canvas layout stay in `settings.json` in the MIDI Maestro configuration directory. If a file from the previous version, called serial-midi, already exists, it is read on the first launch.

To take the mapping to another computer, use **File → Save mapping...**, enter the JSON file path, and copy that file. On the other computer, use **File → Open mapping...**. **Browse...** opens the system file window when it is available. If a port name does not exist on the other computer, the program warns and keeps the saved name until you choose another port.

## License

The code in this repository is MIT. The original Hairless MIDI<->Serial Bridge remains under its own license, the GNU LGPL 2.1 or later.
