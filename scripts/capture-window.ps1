# 截取正在运行的 Tauri 窗口（含被遮挡内容），用于确认真实窗口渲染。
# 用法：powershell -NoProfile -ExecutionPolicy Bypass -File scripts/capture-window.ps1
Add-Type -AssemblyName System.Drawing
$sig = @'
[DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hwnd, IntPtr hdc, uint flags);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);
public struct RECT { public int Left, Top, Right, Bottom; }
'@
$u = Add-Type -MemberDefinition $sig -Name U -Namespace W -PassThru
$p = Get-Process open-design-ip-optimizer -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
if (-not $p) { Write-Output 'window not found'; exit 1 }

$rect = New-Object W.U+RECT
[W.U]::GetWindowRect($p.MainWindowHandle, [ref]$rect) | Out-Null
$w = $rect.Right - $rect.Left
$h = $rect.Bottom - $rect.Top
if ($w -le 0 -or $h -le 0) { Write-Output 'bad window rect'; exit 1 }

$bmp = New-Object System.Drawing.Bitmap $w, $h
$g = [System.Drawing.Graphics]::FromImage($bmp)
$hdc = $g.GetHdc()
[W.U]::PrintWindow($p.MainWindowHandle, $hdc, 2) | Out-Null
$g.ReleaseHdc($hdc)

$out = Join-Path (Split-Path $PSScriptRoot -Parent) 'out\tauri-window.png'
$bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png)
$g.Dispose()
$bmp.Dispose()
Write-Output "captured ${w}x${h} -> $out"
