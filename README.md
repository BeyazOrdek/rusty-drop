# Rusty Drop

Aynı Wi-Fi ağındaki telefon ve PC arasında **QR kod** okutarak, sıfır kurulumla ultra hızlı dosya gönderip almanızı sağlayan Rust aracı (**Rustydex** ailesi).

## Özellikler

- **Telefona uygulama kurmaya gerek yok:** QR kodu kamera ile okut → tarayıcıda modern koyu panel açılır.
- **PC → Telefon:** Pencereye sürükleyip bıraktığın dosyalar anında telefondan tek tıkla indirilebilir.
- **Telefon → PC:** Telefondan seçtiğin fotoğraf/video/dosyalar doğrudan `Downloads\RustyDrop` klasörüne kaydedilir.
- **Tamamen yerel (LAN):** Dosyalar hiçbir bulut sunucusuna gitmez, doğrudan Wi-Fi hızında akar.

## Derleme

```bash
cargo build --release
```
