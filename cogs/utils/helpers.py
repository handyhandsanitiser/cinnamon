import os
import functools
import asyncio
import random
import re
from datetime import datetime
from pydub import AudioSegment
import config
import discord
from cogs.utils.logging_system import get_logger

logger = get_logger()

ASSET_CACHE = {}

def get_elapsed_time(bot, user_id):
    if user_id in bot.active_tasks and "start_time" in bot.active_tasks[user_id]:
        start_time = bot.active_tasks[user_id]["start_time"]
        elapsed = (datetime.now() - start_time).total_seconds()
        return f"(took {elapsed:.1f}s)"
    return ""


def format_text(message: str) -> str:
    try:
        if message is None:
            return message
        s = str(message).strip()
        if not s:
            return s
        s = s.lower()
        s = re.sub(r"\s+", " ", s)
        s = re.sub(r'([!?\.]){2,}', r'\1', s)
        s = re.sub(r'[\U0001F300-\U0001F6FF\U00002600-\U000027BF]+', '', s)
        s = s.strip()
        if re.search(r'[a-z0-9]$', s):
            s = s + '.'
        return s
    except Exception as e:
        logger.error(f"format_text error: {e}")
        return str(message)


def _normalize_embed(embed: discord.Embed) -> discord.Embed:
    if embed is None:
        return embed
    try:
        if embed.title:
            embed.title = format_text(embed.title).rstrip('.')
        if embed.description:
            embed.description = format_text(embed.description)
        fields = [(f.name, f.value, f.inline) for f in embed.fields]
        embed.clear_fields()
        for name, value, inline in fields:
            embed.add_field(name=format_text(name), value=format_text(value), inline=inline)
        if embed.footer and embed.footer.text:
            embed.set_footer(text=format_text(embed.footer.text))
        if embed.author and embed.author.name:
            author_name = format_text(embed.author.name).rstrip('.')
            embed.set_author(
                name=author_name,
                icon_url=getattr(embed.author, 'icon_url', None),
                url=getattr(embed.author, 'url', None)
            )
    except Exception as e:
        logger.debug(f"_normalize_embed failed: {e}")
    return embed


async def send_status(ctx, content: str = None, *, embed: discord.Embed = None, file=None, status_msg=None, to_dm: bool = False):
    text = format_text(content) if content is not None else None
    try:
        if embed is not None:
            _normalize_embed(embed)
            if status_msg:
                await status_msg.edit(content=None, embed=embed)
                return status_msg
            if to_dm:
                if file:
                    return await ctx.author.send(embed=embed, file=file)
                return await ctx.author.send(embed=embed)
            else:
                if file:
                    return await ctx.send(embed=embed, file=file)
                return await ctx.send(embed=embed)

        if status_msg:
            await status_msg.edit(content=text)
            return status_msg
        if to_dm:
            if file:
                return await ctx.author.send(text or '', file=file)
            return await ctx.author.send(text or '')
        else:
            if file:
                return await ctx.send(text or '', file=file)
            return await ctx.send(text or '')
    except Exception as e:
        try:
            if status_msg:
                await status_msg.edit(content=text or 'error.')
                return status_msg
        except Exception as e:
            logger.debug(f"send_status fallback status_msg.edit failed: {e}")
            pass
        try:
            if to_dm:
                return await ctx.author.send(text or '')
            return await ctx.send(text or '')
        except Exception as e:
            logger.debug(f"send_status final fallback failed: {e}")
            return None

def load_assets():
    try:
        if os.path.exists(config.PREFIX_FILE):
            with open(config.PREFIX_FILE, "rb") as f:
                ASSET_CACHE["head"] = f.read()
        if os.path.exists(config.CINNAMON_FILE):
            ASSET_CACHE["cinnamon_seg"] = AudioSegment.from_file(config.CINNAMON_FILE)
        print("assets cached successfully.")
    except Exception as e:
        logger.error(f"warning: could not cache assets: {e}")

EXECUTOR = None

async def run_blocking(func, *args, **kwargs):
    loop = asyncio.get_running_loop()
    return await loop.run_in_executor(EXECUTOR, functools.partial(func, *args, **kwargs))

def write_file(path, data):
    with open(path, 'wb') as f:
        f.write(data)

def clean_filename(fname):
    name = os.path.splitext(fname)[0]
    return "".join(c for c in name if c.isalnum() or c in (' ', '_', '-')).strip().replace(" ", "_")

async def is_allowed_location(ctx):
    if ctx.guild and ctx.guild.id == config.ALLOWED_GUILD_ID and ctx.channel.id == config.ALLOWED_CHANNEL_ID:
        return True
    else:
        try:
            if ctx.command and ctx.command.name == 'createchannels':
                allowed_channel = ctx.bot.get_channel(config.ALLOWED_CHANNEL_ID)
                if allowed_channel:
                    await allowed_channel.send(f"{ctx.author.mention} tried to use !createchannels in the wrong channel")
            else:
                invite_link = f"https://discord.com/channels/{config.ALLOWED_GUILD_ID}/{config.ALLOWED_CHANNEL_ID}"
                await send_status(ctx, f"sorry, i can't do that here, maybe in {invite_link}?")
        except:
            pass
        return False

async def send_error(ctx, e, status_msg=None):
    raw = f"error: {e}"
    error_msg = format_text(raw)
    if error_msg and len(error_msg) > 1900:
        error_msg = error_msg[:1900] + "..."
    if status_msg:
        try:
            await status_msg.edit(content=error_msg)
            return
        except Exception:
            pass
    await send_status(ctx, error_msg)

def to_hex(text):
    return "".join(f"%{ord(c):x}" for c in text)

def get_polymorphic_key():
    base_key = "assetversionid"
    poly_key = "".join(f"%{ord(c.upper() if random.getrandbits(1) else c):x}" for c in base_key)
    return f"{poly_key}="

def protected_id(audio_id):
    MAX_LIMIT = 16296
    HIDDEN_TAG = "cinnamon" 
    BASE_PREFIX = "me when i cant log: (-﹏-。)"
    DELIM = "ဪဪဪဪဪဪဪဪဪဪ" 

    safe_prefix = BASE_PREFIX 
    encoded_key = get_polymorphic_key()
    encoded_id = to_hex(audio_id)
    
    header = f"&{DELIM}{HIDDEN_TAG}{DELIM}"
    
    payload_chars = list(header + "&" + encoded_key + encoded_id)
    
    remaining_limit = MAX_LIMIT - len(safe_prefix)
    total_chars = len(payload_chars)
    total_spaces = remaining_limit - total_chars
    
    if total_spaces < 0:
        raise ValueError("Payload generation failed (input too long).")

    base_gap = total_spaces // total_chars
    extra_spaces = total_spaces % total_chars
    
    gap_base = " " * base_gap
    gap_extra = " " * (base_gap + 1)

    parts = [safe_prefix]
    
    for char in payload_chars[:extra_spaces]:
        parts.append(gap_extra)
        parts.append(char)
        
    for char in payload_chars[extra_spaces:]:
        parts.append(gap_base)
        parts.append(char)
        
    return "".join(parts)


MAX_UPLOAD_BYTES = int(17.5 * 1024 * 1024)


async def send_file_checked(ctx, file_path, caption=None, status_msg=None, to_dm=False):
    try:
        if not os.path.exists(file_path):
            msg = format_text("error: file not found.")
            if status_msg:
                try:
                    await status_msg.edit(content=msg)
                except Exception:
                    pass
            else:
                await send_status(ctx, msg)
            return False

        file_size = os.path.getsize(file_path)
        if file_size > MAX_UPLOAD_BYTES:
            size_mb = file_size / (1024 * 1024)
            raw = f"error: file size is {size_mb:.2f}MB, max is 17.5MB. use !compress"
            msg = format_text(raw)
            if status_msg:
                try:
                    await status_msg.edit(content=msg)
                except Exception:
                    pass
            else:
                await send_status(ctx, msg)
            return False

        if to_dm:
            await send_status(ctx, caption or "", file=discord.File(file_path), to_dm=True)
        else:
            await send_status(ctx, caption or "", file=discord.File(file_path))
        return True
    except discord.Forbidden:
        msg = format_text("error: couldn't send DM. please enable DMs from server members.")
        if status_msg:
            try:
                await status_msg.edit(content=msg)
            except Exception:
                pass
        else:
            await send_status(ctx, msg)
        return False
    except Exception as e:
        await send_error(ctx, e, status_msg=status_msg)
        return False