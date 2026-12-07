# Đóng gói FU Native AI cho Windows (x64)
# Yêu cầu: Rust (https://rustup.rs) + Visual Studio Build Tools (C++)
# Chạy:  powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1

$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

cargo build --release
$out = "dist\FU-Native-AI-windows-x64"
New-Item -ItemType Directory -Force -Path $out | Out-Null
Copy-Item target\release\FUNativeAI.exe $out\
Copy-Item target\release\fuai-cli.exe $out\
Copy-Item README.md $out\

# PDFium cho ảnh thu nhỏ trang PDF
$pdfium = "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F7543/pdfium-win-x64.tgz"
$tmp = Join-Path $env:TEMP "pdfium-win"
New-Item -ItemType Directory -Force -Path $tmp | Out-Null
Invoke-WebRequest $pdfium -OutFile "$tmp\pdfium.tgz"
tar -xzf "$tmp\pdfium.tgz" -C $tmp
Copy-Item "$tmp\bin\pdfium.dll" $out\

# Tesseract OCR (tuỳ chọn, đóng gói kèm để OCR chạy ngay không cần cài)
try {
    choco install tesseract -y --no-progress | Out-Null
    $tess = "C:\Program Files\Tesseract-OCR"
    if (Test-Path $tess) {
        Copy-Item $tess "$out\tesseract" -Recurse
        foreach ($l in @("vie", "eng")) {
            Invoke-WebRequest "https://github.com/tesseract-ocr/tessdata_fast/raw/main/$l.traineddata" -OutFile "$out\tesseract\tessdata\$l.traineddata"
        }
    }
} catch { Write-Warning "Không đóng gói được Tesseract: $_" }

Compress-Archive -Force -Path "$out\*" -DestinationPath "dist\FU-Native-AI-windows-x64.zip"
Write-Host "Xong: dist\FU-Native-AI-windows-x64.zip"
