#!/bin/bash
# Movies whose picture and sound do not begin together, and one in fragments (ffmpeg 7):
#   late-sound.mp4        the sound begins 0.5 s after the picture
#   late-picture.mp4      the picture begins 0.52 s after the sound (an empty edit)
#   late-sound.mkv .ts, late-picture.mkv .ts  the same for the system's and the optional decoder
#   late-sound-he.mp4, late-picture-he.mp4    the same in HE-AAC (only on a Mac: its encoder)
#   fragmented.mp4        both together, in fragments, without edit lists
# The picture gets brighter by 4 with each frame, from 40. In the time of the movie the tone begins at 1.0 s in each.
#   pieces.mp4            the same in four fragments, the first of them in the header
#   no-length.mp3         3 s of silence and 3 of noise, a varying bit rate, no length written
set -e
cd "$(dirname "$0")"
picture=(-f lavfi -i "nullsrc=s=64x36:r=25:d=1.6,geq=lum=40+4*N:cb=128:cr=128")
tone() { echo "aevalsrc='if(gte(t,$1),0.5*sin(2*PI*440*t),0)':s=48000:d=$2"; }
coded=(-map 0:v -map 1:a -c:v libx264 -preset veryfast -crf 8 -pix_fmt yuv420p -c:a aac -b:a 32k -ac 1 -fflags +bitexact -flags:v +bitexact -flags:a +bitexact)
ffmpeg -v error -y "${picture[@]}" -itsoffset 0.5 -f lavfi -i "$(tone 0.5 1.1)" "${coded[@]}" late-sound.mp4
ffmpeg -v error -y -itsoffset 0.5 "${picture[@]}" -f lavfi -i "$(tone 1 2.1)" "${coded[@]}" -fps_mode passthrough late-picture.mp4
for late in sound picture; do
  for to in mkv ts; do ffmpeg -v error -y -i late-$late.mp4 -c copy -fflags +bitexact late-$late.$to; done
done
he=("${coded[@]/%aac/aac_at}" -profile:a 4)
ffmpeg -v error -y "${picture[@]}" -itsoffset 0.5 -f lavfi -i "$(tone 0.5 1.1)" "${he[@]}" late-sound-he.mp4
ffmpeg -v error -y -itsoffset 0.5 "${picture[@]}" -f lavfi -i "$(tone 1 2.1)" "${he[@]}" -fps_mode passthrough late-picture-he.mp4
ffmpeg -v error -y "${picture[@]}" -f lavfi -i "$(tone 1 1.6)" "${coded[@]}" -bf 0 -movflags frag_keyframe+empty_moov+default_base_moof fragmented.mp4
ffmpeg -v error -y "${picture[@]}" -f lavfi -i "$(tone 1 1.6)" "${coded[@]}" -bf 0 -g 13 -movflags frag_keyframe pieces.mp4
ffmpeg -v error -y -f lavfi -i "aevalsrc='if(gte(t,3),0.4*(random(0)-0.5),0)':s=16000:d=6" -c:a libmp3lame -q:a 7 -write_xing 0 -id3v2_version 0 no-length.mp3
