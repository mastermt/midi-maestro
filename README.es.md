# MIDI Maestro

[English](README.md) · [Português (Brasil)](README.pt-BR.md) · Español

Aplicación de escritorio que conecta puertos seriales, puertos MIDI, puertos MIDI virtuales y RTP-MIDI. Sirve para copiar mensajes de un puerto a varios otros, con cambios MIDI en cada destino. También atiende dispositivos como Arduinos que envían y reciben MIDI por el puerto serial.

Esta es una reimplementación independiente en Rust y [egui](https://github.com/emilk/egui). Sigue el propósito de [Hairless MIDI<->Serial Bridge](https://github.com/projectgus/hairless-midiserial), de Angus Gratton, pero **no es ese proyecto** y no reutiliza el código Qt/C++ original. El original está archivado y se distribuye bajo la GNU LGPL 2.1 o posterior.

La interfaz sigue el idioma del sistema. Hay inglés, portugués de Brasil y español. Cualquier otro idioma cae en inglés. El menú **Idioma** puede mantener el idioma del sistema o elegir uno de los tres.

## Qué hace el programa

- Muestra cada puerto como un nodo en un lienzo. Una barra flotante crea nodos de serial, entrada MIDI, salida MIDI, entrada virtual, salida virtual y RTP-MIDI. Cada nodo de entrada serial tiene el interruptor que abre o cierra ese puerto y el botón **Actualizar puertos**.
- Conecta una salida con una entrada mediante un cable. El mensaje que sale de un nodo se copia a todos los nodos conectados a él.
- Acepta varias entradas y varias salidas al mismo tiempo.
- El botón de configuración amplía el nodo y muestra el puerto, la velocidad serial o la dirección de red, además de la lista de cambios MIDI ya disponible: transponer notas hasta 12 semitonos, desplazar octavas, dejar de copiar un control como el sustain, cambiar el número de un control, cambiar el canal o bloquear un tipo de mensaje.
- Las reglas del nodo de destino valen para lo que llega a él, en el orden de la lista.
- Reenvía el serial en ambos sentidos:
  - los bytes del serial se arman en mensajes MIDI, incluso con estado en curso;
  - los mensajes de tiempo real (`0xF8`–`0xFE`) salen al momento, incluso en medio de otro mensaje;
  - SysEx llega hasta el byte `0xF7`;
  - el cuadro de depuración `{0xFF, 0, 0, tamaño, texto}` de ttymidi aparece en el registro y no se envía como MIDI.
- Crea puertos MIDI virtuales de entrada y de salida en Linux y macOS. En Windows, la salida virtual la crea Windows MIDI Services, en Windows 11 25H2 o posterior, y no depende de loopMIDI. La entrada virtual en Windows todavía pide el controlador de loopMIDI (`teVirtualMIDI64.dll`). Sin ese controlador, cree el puerto de entrada en loopMIDI y elíjalo en un nodo MIDI común.
- Abre una sesión RTP-MIDI en cada nodo. El primer nodo usa los puertos 5004 y 5005, y el siguiente usa el próximo par libre. El modo servidor acepta invitaciones. El modo cliente indica la IP y el puerto y usa **Conectar**. El puerto de control es par, y el de datos es el siguiente. **Aplicar** cambia el par sin congelar la ventana. Esta sesión no envía diario de recuperación.
- Muestra un registro de tráfico, con la opción de depurar cada mensaje MIDI.
- El menú **Transcripción** abre un piano roll separado. **Grabar** guarda en memoria los mensajes de las entradas abiertas, con el instante, la velocidad, la duración de las notas y los controles de la ejecución. **Detener** termina la grabación. **Iniciar** reproduce la toma en las salidas abiertas y mueve el cursor en el piano roll. **Guardar MIDI...** escribe un archivo `.mid`.
- Guarda el grafo, los puertos y las preferencias.
- El menú **Archivo** guarda el mapeo actual en un archivo JSON y abre ese archivo en otro equipo. El archivo lleva los nodos, los cables, los puertos elegidos y los cambios MIDI. El tema y las demás preferencias quedan solo en este equipo.

El valor predeterminado del serial sigue siendo 115200, 8 bits, sin paridad, 1 bit de parada y sin control de flujo. En Linux, al abrir el serial, el programa intenta activar el modo de baja latencia del controlador.

## Cómo compilar y ejecutar

Hace falta Rust estable (1.95 o posterior) y las bibliotecas de desarrollo del sistema.

### Linux

En Debian o Ubuntu:

```bash
sudo apt-get update
sudo apt-get install -y pkg-config libasound2-dev libudev-dev \
  libxkbcommon-dev libx11-dev libxcursor-dev libxi-dev libxrandr-dev \
  libgl1-mesa-dev libwayland-dev
```

Para acceder al puerto serial, el usuario normalmente necesita estar en el grupo `dialout`:

```bash
sudo usermod -aG dialout "$USER"
```

Cierre la sesión y vuelva a entrar después de ese comando.

Los puertos virtuales usan el secuenciador ALSA.

### Compilar

```bash
cargo build --release
cargo test
```

### Ejecutar

```bash
cargo run --release
```

### Windows

El ejecutable de 64 bits está en la release del repositorio, en el archivo `midi-maestro.exe` o en el zip `midi-maestro-windows-x64.zip`. No hace falta instalar Rust para abrir el programa.

Para generar el ejecutable desde Linux:

```bash
sudo apt-get install -y gcc-mingw-w64-x86-64
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

El archivo generado es `target/x86_64-pc-windows-gnu/release/midi-maestro.exe`.

## Uso

1. En la barra flotante, pulse el icono del puerto que quiere crear. Cada botón muestra el conector MIDI de 5 pines, en un color propio.
2. Pulse el icono de configuración del nodo, elija el puerto y, si quiere, agregue cambios MIDI.
3. Arrastre del pin de salida de un nodo al pin de entrada de otro. El cable copia los mensajes.
4. En cada nodo de entrada serial, elija el puerto y encienda el interruptor para abrir ese serial. El interruptor empieza apagado. **Actualizar puertos**, en el mismo nodo, vuelve a listar los puertos de este equipo.
5. Los puertos MIDI, virtuales y RTP-MIDI se abren cuando el nodo ya tiene el puerto o la dirección definidos.
6. Los indicadores del nodo parpadean cuando hay tráfico.
7. Marque **Depurar mensajes MIDI** para ver cada mensaje en el registro.
8. Apague el interruptor del nodo serial antes de grabar otro firmware en el Arduino, porque el nodo ocupa el puerto.
9. En **Transcripción → Piano roll...**, abra la entrada que va a tocar, pulse **Grabar**, toque y pulse **Detener**. El piano roll muestra la altura, la duración y la velocidad de cada nota. La franja de abajo muestra expresión, modulación, presión o pitch bend, cuando llegaron esos mensajes. **Iniciar** vuelve a tocar la toma. **Guardar MIDI...** abre la ruta del archivo. **Examinar...** usa la ventana de archivos del sistema cuando está disponible. **Guardar** escribe el `.mid`.

En un nodo RTP-MIDI, elija **Servidor** para aceptar invitaciones, o **Cliente**, indique la IP y el puerto de control del otro equipo y pulse **Conectar**. El nombre del equipo también vale: el cliente prefiere la dirección IPv4 cuando el nombre tiene las dos. El indicador queda amarillo mientras espera, verde cuando la sesión se abre y rojo si el puerto no se puede abrir o si el otro lado no responde. En el otro lado, use el puerto de control y el puerto siguiente para los datos. El firewall de los dos equipos necesita dejar pasar esos dos puertos UDP.

Con dos monitores, maximizar la ventana en el segundo monitor mantiene la ventana en ese monitor.

El menú **Estilo** elige un tema: Predeterminado, Claro o Prophet-5. En **Temas...** se puede cambiar la fuente, el tamaño del texto, la forma de los botones y los colores. El tema Prophet-5 usa interruptores rectangulares de encendido y apagado, con lámpara ámbar. El tema elegido queda en `settings.json`.

Las preferencias y el dibujo del lienzo quedan en `settings.json` en el directorio de configuración de MIDI Maestro. Si ya existe un archivo de la versión anterior, llamada serial-midi, se lee en la primera apertura.

Para llevar el mapeo a otro equipo, use **Archivo → Guardar mapeo...**, indique la ruta del archivo JSON y copie ese archivo. En el otro equipo, use **Archivo → Abrir mapeo...**. **Examinar...** abre la ventana de archivos del sistema cuando está disponible. Si el nombre de un puerto no existe en el otro equipo, el programa avisa y mantiene el nombre guardado hasta que usted elija otro puerto.

## Licencia

El código de este repositorio es MIT. Hairless MIDI<->Serial Bridge original sigue bajo su propia licencia, la GNU LGPL 2.1 o posterior.
