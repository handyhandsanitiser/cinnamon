import io
import struct
import os
import uuid
import random
import subprocess
import json
import tempfile
from pydub import AudioSegment
import config
from cogs.utils.helpers import ASSET_CACHE
import numpy as np
import soundfile as sf
import pyloudnorm as pyln
from scipy.signal import butter, lfilter
from PIL import Image
from PIL.PngImagePlugin import PngInfo

def process_intro(main_path, intro_path, output_path, export_format, preserve_channels=False):
    main = AudioSegment.from_file(main_path)
    intro = AudioSegment.from_file(intro_path)
    combined = intro + main
    # mp3 with >2ch causes issues in some players, downmix unless caller says no
    try:
        if (not preserve_channels) and isinstance(export_format, str) and export_format.lower() == "mp3" and combined.channels > 2:
            combined = combined.set_channels(2)
    except Exception:
        pass
    combined.export(output_path, format=export_format)

def process_32mono(input_path, output_file, bait_path, add_watermark=True):
    SLOWDOWN_FACTOR = 4.0
    HIGH_QUALITY_RATE = 176400
    input_segment = AudioSegment.from_file(input_path)
    if add_watermark:
        cinnamon_segment = ASSET_CACHE.get("cinnamon_seg")
        if not cinnamon_segment:
            cinnamon_segment = AudioSegment.from_file(config.CINNAMON_FILE)
        audio = cinnamon_segment + input_segment
    else:
        audio = input_segment
    audio_high_res = audio.set_frame_rate(HIGH_QUALITY_RATE)
    new_slow_rate = int(HIGH_QUALITY_RATE / SLOWDOWN_FACTOR)
    audio_slowed = audio_high_res._spawn(
        audio_high_res.raw_data,
        overrides={"frame_rate": new_slow_rate}
    )
    middle_buffer = io.BytesIO()
    audio_slowed.export(
        middle_buffer, 
        format="ogg", 
        parameters=["-ar", str(HIGH_QUALITY_RATE)] 
    )
    middle_bytes = middle_buffer.getvalue()
    head_bytes = ASSET_CACHE.get("head")
    if not head_bytes:
        with open(config.PREFIX_FILE, "rb") as f: head_bytes = f.read()
    with open(bait_path, "rb") as f:
        tail_bytes = f.read()
    with open(output_file, "wb") as out_f:
        out_f.write(head_bytes)
        out_f.write(middle_bytes)
        out_f.write(tail_bytes)

def process_compression(input_path, output_path):
    import shutil
    ext = output_path.split('.')[-1].lower()
    target_bitrate = 96
    target_sample_rate = 44100

    try:
        audio = AudioSegment.from_file(input_path)
    except Exception as e:
        print(f"Failed to load audio: {e}")
        try:
            shutil.copy(input_path, output_path)
        except Exception:
            pass
        return

    audio = audio.set_frame_rate(target_sample_rate)
    temp_dir = tempfile.gettempdir()
    temp_output = os.path.join(temp_dir, f"temp_compress_{uuid.uuid4().hex}.{ext}")

    try:
        if ext == "mp3":
            audio.export(temp_output, format="mp3", bitrate=f"{target_bitrate}k")
        elif ext == "ogg":
            audio.export(temp_output, format="ogg", parameters=["-b:a", f"{target_bitrate}k"])
        elif ext == "m4a":
            audio.export(temp_output, format="ipod", bitrate=f"{target_bitrate}k")
        elif ext == "wav":
            audio.export(temp_output, format="mp3", bitrate=f"{target_bitrate}k")
        else:
            audio.export(temp_output, format="mp3", bitrate=f"{target_bitrate}k")

        if os.path.exists(temp_output):
            try:
                shutil.move(temp_output, output_path)
            except Exception:
                # windows sometimes locks the temp file, copy+delete as fallback
                try:
                    shutil.copy(temp_output, output_path)
                except Exception:
                    pass
                try:
                    os.remove(temp_output)
                except Exception:
                    pass
        else:
            try:
                shutil.copy(input_path, output_path)
            except Exception:
                pass
    except Exception as e:
        print(f"Compression failed: {e}")
        try:
            if os.path.exists(temp_output):
                try:
                    os.remove(temp_output)
                except Exception:
                    pass
        except Exception:
            pass
        try:
            shutil.copy(input_path, output_path)
        except Exception:
            pass

def process_loud(input_path, output_path, export_format):
    audio = AudioSegment.from_file(input_path)
    if audio.channels < 2: audio = audio.set_channels(2)
    (audio + 300).export(output_path, format=export_format)

def process_2db(input_path, output_path, export_format):
    audio = AudioSegment.from_file(input_path)
    audio = audio.high_pass_filter(10)
    peak = audio.max_dBFS
    target = -2.0
    gain_needed = target - peak
    audio = audio.apply_gain(gain_needed)
    if export_format in ["mp3", "ogg"]:
        audio = audio.apply_gain(-0.5) # extra headroom for lossy
    audio.export(output_path, format=export_format)

def process_nobass(input_path, output_path, export_format):
    audio = AudioSegment.from_file(input_path)
    (audio.high_pass_filter(300) + 4).export(output_path, format=export_format)

def process_create_channels(input_path, output_path, num_channels):
    try:
        audio = AudioSegment.from_file(input_path)
        if audio.channels > 1:
            audio = audio.set_channels(1)
        channel_list = [audio for _ in range(num_channels)]
        multi_channel_audio = AudioSegment.from_mono_audiosegments(*channel_list)
        multi_channel_audio.export(
            output_path,
            format="ogg",
            codec="libvorbis",
            parameters=["-ac", str(num_channels)]
        )
    except Exception as e:
        print(f"Error in process_create_channels: {e}")
        import traceback
        traceback.print_exc()
        raise Exception(f"Failed to create {num_channels} channel audio: {str(e)}")

def process_convert(input_path, output_path, export_fmt):
    audio = AudioSegment.from_file(input_path)
    audio.export(output_path, format=export_fmt)

def calc_ogg_crc(data):
    crc_table = [0] * 256
    for i in range(256):
        r = i << 24
        for _ in range(8):
            r = (r << 1) ^ 0x04c11db7 if r & 0x80000000 else r << 1
        crc_table[i] = r & 0xffffffff
    crc = 0
    for byte in data:
        crc = (crc << 8) ^ crc_table[((crc >> 24) ^ byte) & 0xff]
    return crc & 0xffffffff

def get_pages(data_bytes, new_serial):
    pages = []
    offset = 0
    while offset < len(data_bytes):
        if data_bytes[offset:offset+4] == b'OggS':
            segments = data_bytes[offset+26]
            p_size = 27 + segments + sum(data_bytes[offset+27:offset+27+segments])
            page = bytearray(data_bytes[offset:offset+p_size])
            struct.pack_into('<I', page, 14, new_serial)
            pages.append(page)
            offset += p_size
        else:
            offset += 1
    return pages

def write_page(page, seq, force_type=None, clear_eos=False):
    new_page = bytearray(page)
    struct.pack_into('<I', new_page, 18, seq)
    if force_type is not None: 
        new_page[5] = force_type
    if clear_eos:
        new_page[5] &= ~0x04 
    struct.pack_into('<I', new_page, 22, 0)
    struct.pack_into('<I', new_page, 22, calc_ogg_crc(new_page))
    return new_page

def process_fullbait(input_path, output_file, bait_path, add_watermark=True):
    SERIAL_A = 0x0000737E
    SERIAL_B = 0x000056B4
    HIGH_RATE = 176400
    SLOW_RATE = 44100

    seg_payload = AudioSegment.from_file(input_path)
    if add_watermark:
        cinnamon_segment = ASSET_CACHE.get("cinnamon_seg")
        if not cinnamon_segment:
            cinnamon_segment = AudioSegment.from_file(config.CINNAMON_FILE)
        combined = cinnamon_segment + seg_payload
    else:
        combined = seg_payload
    
    combined_high = combined.set_frame_rate(HIGH_RATE)
    audio_slowed = combined_high._spawn(combined_high.raw_data, overrides={"frame_rate": SLOW_RATE})

    buffer_a = io.BytesIO()
    audio_slowed.export(buffer_a, format="ogg", parameters=["-ar", str(HIGH_RATE)])
    stream_a_bytes = buffer_a.getvalue()

    with open(bait_path, "rb") as f:
        stream_b_bytes = f.read()

    p_a = get_pages(stream_a_bytes, SERIAL_A)
    p_b = get_pages(stream_b_bytes, SERIAL_B)

    final_data = bytearray()
    for i in range(3):
        if i < len(p_b): final_data.extend(write_page(p_b[i], i, clear_eos=True))
    final_data.extend(write_page(p_b[0], 0, force_type=0x02)) 
    final_data.extend(write_page(p_a[0], 0, force_type=0x02))
    for i in range(1, len(p_a)): final_data.extend(write_page(p_a[i], i, clear_eos=True))
    final_data.extend(b'\x0D\x20')
    b_seq = 3
    for i in range(3, len(p_b)):
        is_last = (i == len(p_b) - 1)
        flag = 0x04 if is_last else 0x00
        final_data.extend(write_page(p_b[i], b_seq, force_type=flag))
        b_seq += 1

    with open(output_file, "wb") as f:
        f.write(final_data)

def butter_highpass(cutoff, fs, order=3):
    nyq = 0.5 * fs
    return butter(order, cutoff / nyq, btype="high")

def butter_bandpass(low, high, fs, order=2):
    nyq = 0.5 * fs
    return butter(order, [low / nyq, high / nyq], btype="band")

def apply_filter(audio, b, a):
    return lfilter(b, a, audio, axis=0)

def vocal_saturate(x, drive=1.15):
    return np.tanh(x * drive) / np.tanh(drive)

def rms_compressor(x, threshold=0.11, ratio=4.5):
    rms = np.sqrt(np.mean(x**2, axis=0, keepdims=True))
    gain = np.minimum(1.0, (threshold / (rms + 1e-9)) ** (ratio - 1))
    return x * gain

def process_loudv2(input_path, output_path, export_format):
    audio, sr = sf.read(input_path)

    if audio.ndim == 1:
        audio = np.stack([audio, audio], axis=1)

    b, a = butter_highpass(85, sr, order=3)
    audio = apply_filter(audio, b, a)

    b, a = butter_bandpass(1800, 4800, sr, order=2)
    vocal_band = apply_filter(audio, b, a)
    audio = audio + (vocal_band * 0.5)

    audio = rms_compressor(audio, threshold=0.13, ratio=3.5)
    audio = vocal_saturate(audio, drive=1.15)
    audio = rms_compressor(audio, threshold=0.10, ratio=4.5)
    audio = vocal_saturate(audio, drive=1.08)

    try:
        meter = pyln.Meter(sr)
        current_loudness = meter.integrated_loudness(audio)
        target_loudness = 12.0
        audio = pyln.normalize.loudness(audio, current_loudness, target_loudness)
    except:
        pass

    audio = np.clip(audio, -1.0, 1.0)

    audio_int16 = (audio * 32767).astype(np.int16)
    
    if audio.ndim == 1:
        channels = 1
        raw_data = audio_int16.tobytes()
    else:
        channels = audio.shape[1]
        raw_data = audio_int16.flatten().tobytes()
        
    seg = AudioSegment(data=raw_data, sample_width=2, frame_rate=sr, channels=channels)
    seg.export(output_path, format=export_format)

def process_mp3bait(decoy_path, hidden_path, output_path):
    TARGET_HIDDEN_SIZE = 500_000
    marker_size = 2048
    
    def _get_duration(path):
        result = subprocess.run(
            ["ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "json", path],
            capture_output=True, text=True, check=True
        )
        return float(json.loads(result.stdout)["format"]["duration"])
    
    def _convert_decoy(path):
        temp = os.path.join(tempfile.gettempdir(), f"{uuid.uuid4().hex}.mp3")
        try:
            audio = AudioSegment.from_file(path).set_channels(1)
            audio.export(temp, format="mp3", parameters=["-map_metadata", "-1"])
            with open(temp, "rb") as f:
                return f.read()
        finally:
            if os.path.exists(temp):
                os.remove(temp)
    
    def _convert_hidden_compressed(path):
        duration = _get_duration(path)
        bitrate_bps = (TARGET_HIDDEN_SIZE * 8) / duration
        bitrate_kbps = max(8, int(bitrate_bps / 1000))
        
        temp = os.path.join(tempfile.gettempdir(), f"{uuid.uuid4().hex}.mp3")
        try:
            subprocess.run(
                ["ffmpeg", "-y", "-i", path, "-ar", "48000", "-ac", "2", 
                 "-b:a", f"{bitrate_kbps}k", "-map_metadata", "-1", temp],
                check=True, capture_output=True
            )
            with open(temp, "rb") as f:
                return f.read()
        finally:
            if os.path.exists(temp):
                os.remove(temp)
    
    decoy = _convert_decoy(decoy_path)
    hidden = _convert_hidden_compressed(hidden_path)
    
    with open(output_path, "wb") as f:
        f.write(decoy)
        marker = b"STOP"
        remaining = marker_size - len(marker)
        f.write(b"\x00" * (remaining // 2))
        f.write(marker)
        f.write(b"\xFF" * (remaining - remaining // 2))
        f.write(hidden)


def process_stereobait(effect1_path, effect2_path, out_path, ffmpeg_bin=None):
    from pydub import AudioSegment
    import numpy as np
    import shutil
    import subprocess

    seg1 = AudioSegment.from_file(effect1_path)
    seg2 = AudioSegment.from_file(effect2_path)

    target_rate = seg1.frame_rate
    seg1 = seg1.set_frame_rate(target_rate).set_sample_width(2)
    seg2 = seg2.set_frame_rate(target_rate).set_sample_width(2)

    if seg1.channels == 1:
        e1_ch1 = e1_ch2 = seg1
    else:
        splits = seg1.split_to_mono()
        e1_ch1 = splits[0]
        e1_ch2 = splits[1] if len(splits) > 1 else splits[0]

    if seg2.channels == 1:
        e2_mono = seg2
        e2_chs = [e2_mono] * 30
    else:
        s = seg2.split_to_mono()
        a = s[0]
        b = s[1] if len(s) > 1 else s[0]
        e2_chs = [(a if i % 2 == 0 else b) for i in range(30)]

    chs = [e1_ch1, e1_ch2] + e2_chs

    arrs = [np.array(c.get_array_of_samples(), dtype=np.int16) for c in chs]
    minlen = min(len(a) for a in arrs)
    arrs = [a[:minlen] for a in arrs]

    stacked = np.stack(arrs, axis=1)
    pcm_bytes = stacked.astype(np.int16).tobytes()

    ffmpeg_bin = ffmpeg_bin or shutil.which("ffmpeg")
    if not ffmpeg_bin:
        raise RuntimeError("ffmpeg not found on PATH")

    if not out_path.lower().endswith('.ogg'):
        raise RuntimeError("output must be .ogg")

    cmd = [
        ffmpeg_bin, '-y',
        '-f', 's16le',
        '-ar', str(target_rate),
        '-ac', '32',
        '-i', 'pipe:0',
        '-c:a', 'libvorbis',
        out_path
    ]

    proc = subprocess.run(cmd, input=pcm_bytes, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    out_text = proc.stdout.decode('utf-8', errors='replace') if isinstance(proc.stdout, (bytes, bytearray)) else str(proc.stdout)
    if proc.returncode != 0:
        raise RuntimeError(f"ffmpeg failed: {out_text}")

def process_img_bait(image_path, audio_path, output_path):
    if not image_path.lower().endswith(('.png', '.jpg', '.jpeg', '.gif', '.bmp')):
        raise ValueError(f"Invalid image file: {image_path}")
    if not audio_path.lower().endswith('.mp3'):
        raise ValueError(f"Invalid audio file for img bait (must be .mp3): {audio_path}")

    target_image = Image.open(image_path)

    try:
        audio = AudioSegment.from_file(audio_path)
    except Exception as e:
        raise ValueError(f"Failed to load audio for embedding: {e}")

    if audio.channels < 2:
        audio = audio.set_channels(2)

    buf = io.BytesIO()
    audio.export(buf, format="mp3", parameters=["-map_metadata", "-1"])
    audio_bytes = buf.getvalue()

    metadata = PngInfo()
    metadata.add_text("", audio_bytes)

    target_image.save(output_path, pnginfo=metadata)