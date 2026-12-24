# Contribuir a Chibi Companion ✨

¡Gracias por tu interés en contribuir! Puedes colaborar mejorando el motor en Rust o compartiendo nuevos paquetes de personajes originales.

## Contribuir con código
1. Haz un fork del repositorio y crea una rama desde `main`:
   ```powershell
   git checkout -b feat/mi-mejora
   ```
2. Verifica que todo compile sin advertencias y que pasen las pruebas:
   ```powershell
   cargo test
   cargo build --release
   ```
3. Abre un Pull Request explicando los cambios.

## Contribuir con un paquete de personaje
- Usa únicamente arte original o con licencia compatible (MIT / CC0 / CC-BY).
- Sigue la estructura de `characters/_template/`:
  - `characters/<id-en-minusculas>/character.toml`
  - `characters/<id-en-minusculas>/sprites/idle.png` (y los gestos opcionales).
- Usa PNG transparentes de `512x512` (puedes prepararlos con `ChibiCompanion.exe --prepare-sprites <in> <out>`).
