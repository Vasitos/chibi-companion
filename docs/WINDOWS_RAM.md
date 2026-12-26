# Pruebas de memoria en Windows

Desde Linux, abre el PR en GitHub y entra en **Checks → Build & Test (Windows)**. El trabajo de Windows ejecuta los tests de Rust, compila en Release y registra cuatro perfiles de la mascota durante diez segundos cada uno. Los resultados están en **Measure Windows companion memory**. El ejecutor de CI usa compilación acelerada y un escritorio virtual. Sus números sirven para detectar fallos de arranque y cambios grandes.

## Prueba local

En Windows 10 u 11 con Rust MSVC, Visual Studio Build Tools para C++ y Node.js, abre PowerShell en la raíz del repositorio y ejecuta cada paso si el anterior terminó correctamente.

```powershell
cargo test --locked
node docs/web/tests/check.mjs
cargo build --release --locked
.\scripts\measure-windows-ram.ps1 -Seconds 30 | Format-Table -AutoSize
```

El script usa una copia temporal del ejecutable y los personajes, con Mochi Cat a 190 px, idioma español, acciones rápidas y comprobación de actualizaciones desactivada. Al finalizar cierra solo los procesos que creó y elimina la copia. Para comparar dos compilaciones usa el mismo equipo y los mismos personajes. Pasa la ruta del otro ejecutable con `-Binary`. Repite tres veces y compara medianas por perfil. Las poses son aleatorias.

- **WorkingSetMiB** indica las páginas residentes, incluidas las compartidas.
- **PrivateBytesMiB** indica memoria privada comprometida. Puede incluir páginas fuera de la RAM.
- **PeakWorkingSetMiB** indica el máximo residente desde el arranque.

No compares directamente estas columnas con la PSS de Linux ni las sumes. En el Administrador de tareas, pestaña Detalles, añade las columnas de PID, línea de comandos y conjunto de trabajo privado para separar Studio y la mascota.

## Comprobaciones visuales

1. Ejecuta `target\release\ChibiCompanion.exe`. Cierra Studio con la X. Comprueba que queda el proceso con `--companion`, que el icono de la bandeja sigue disponible y que permite reabrir Studio. Repite con cambios sin guardar en el editor y comprueba que pide guardarlos.
2. Revisa globos en español, inglés y japonés, un nombre de personaje japonés, el menú y el cronómetro. Prueba escalas de pantalla del 100 % y 150 %.
3. Alterna Balanceado, Optimizado, Eco y Ultra Eco. Comprueba animaciones en Balanceado y el cambio de nitidez a tamaños grandes. Verifica que Pomodoro mantiene el tiempo.
4. Conecta y desconecta un amigo en Chibi Link, vuelve a conectar al mismo personaje y prueba el arrastre. Observa la memoria y los objetos GDI durante 20 ciclos. Deben estabilizarse.
5. Prepara una imagen grande, exporta e importa un paquete y verifica la transparencia, las skins y el resultado. Repite los cambios de personaje y de ventana durante diez minutos para observar la tendencia.
