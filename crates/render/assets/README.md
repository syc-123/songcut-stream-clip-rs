`pillow-default-aileron.ttf` is the reduced Aileron Regular that Pillow embeds for
`ImageFont.load_default(size)` (Aileron by Sora Sagano, dotcolon.net, released under CC0).
The Python studio fell back to it when a theme font was not installed; the Rust renderer
uses the same file so the fallback measures and draws the same way.
