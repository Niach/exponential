#!/bin/bash
# media.sh <dir>: the made-up pictures, clips and files of the run (ffmpeg).
set -euo pipefail
mkdir -p "$1"; cd "$1"
ff() { ffmpeg -v error -y "$@"; }
ff -f lavfi -i mandelbrot=size=1600x1000:rate=1 -frames:v 1 chart.png
ff -f lavfi -i gradients=size=1200x1600:c0=0x2255aa:c1=0xeeaa33:nb_colors=2 -frames:v 1 -q:v 3 photo.jpg
ff -f lavfi -i testsrc2=size=600x3000:rate=1 -frames:v 1 tall.png
ff -f lavfi -i testsrc2=size=1280x720:rate=30 -f lavfi -i sine=440 -t 6 -c:v libx264 -pix_fmt yuv420p -c:a aac -movflags +faststart clip.mp4
ff -ss 2 -i clip.mp4 -frames:v 1 poster.jpg
ff -f lavfi -i sine=330 -t 5 -c:a aac note.m4a
ff -f lavfi -i "testsrc2=size=1920x1080:rate=30,noise=alls=100:allf=t" -t 12 -c:v libx264 -preset ultrafast -b:v 33M -minrate 33M -maxrate 33M -bufsize 33M -pix_fmt yuv420p -movflags +faststart big.mp4
dd if=/dev/urandom of=big.zip bs=1048576 count=50 2>/dev/null
echo "This is not a picture." > fake.png
for n in 1 2 3; do ff -f lavfi -i "color=c=$([ $n = 1 ] && echo red || { [ $n = 2 ] && echo green || echo blue; }):size=$((600 + n * 100))x800" -frames:v 1 -q:v 3 "pick-$n.jpg"; done
python3 - <<'P'
lines = "".join(f"1 0 0 1 72 {740 - i * 16} Tm (Quarterly report) Tj " for i in range(40))
stream = f"BT /F1 12 Tf {lines}ET"
objects = ["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
           "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
           f"<< /Length {len(stream)} >>\nstream\n{stream}\nendstream", "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"]
out, at = "%PDF-1.4\n", []
for i, o in enumerate(objects):
    at.append(len(out)); out += f"{i + 1} 0 obj\n{o}\nendobj\n"
start = len(out)
out += f"xref\n0 {len(at) + 1}\n0000000000 65535 f \n" + "".join(f"{a:010d} 00000 n \n" for a in at)
out += f"trailer << /Size {len(at) + 1} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n"
open("report.pdf", "w").write(out + "% " + "x" * 6000 + "\n")
P
ls -l
