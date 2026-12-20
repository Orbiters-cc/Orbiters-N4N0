# Orbiters - N4N0: keeps Deno's prepared copy of YouTube's player between searches (yt-dlp's own cache, off by default
# in yt-dlp 2026.12.12 because it does not rotate the files; N4N0 keeps only the newest ones).
try:
    from yt_dlp.extractor.youtube.jsc._builtin.ejs import EJSBaseJCP
    EJSBaseJCP._ENABLE_PREPROCESSED_PLAYER_CACHE = True
except Exception:
    pass
