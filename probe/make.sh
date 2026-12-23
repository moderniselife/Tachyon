set -e; mkdir -p media; D=${1:-60}; python3 probe/pgs.py subs.sup $D
F="ffmpeg -v error -y"
$F -f lavfi -i "testsrc2=s=1440x1080:r=24000/1001:d=$D,noise=alls=14:allf=t" -f lavfi -i "sine=440:r=48000:d=$D" -c:v libx264 -preset veryfast -profile:v high -level 4.1 -pix_fmt yuv420p -b:v 16M -maxrate 24M -bufsize 30M -g 240 -c:a pcm_s24le -ac 2 base.mkv
M="-map_metadata -1 -c:v copy"
$F -i base.mkv $M -c:a aac media/1-aac.mkv
$F -i base.mkv -i subs.sup -map 0 -map 1 $M -c:a aac -c:s copy -disposition:s 0 -metadata:s:s:0 language=eng media/2-aac-pgs.mkv
$F -i base.mkv $M -c:a flac -sample_fmt s32 media/3-flac24.mkv
$F -i base.mkv -i subs.sup -map 0 -map 1 $M -c:a flac -sample_fmt s32 -c:s copy -disposition:s 0 -metadata:s:s:0 language=eng media/4-flac24-pgs.mkv
$F -i base.mkv $M -c:a flac -sample_fmt s16 media/5-flac16.mkv
$F -t 30 -i base.mkv -c:v libx264 -preset veryfast -profile:v high10 -pix_fmt yuv420p10le -b:v 8M -c:a aac media/6-hi10p.mkv
ls -la media; ffprobe -v error -show_entries stream=codec_name,profile,sample_fmt,width -of compact media/4-flac24-pgs.mkv
