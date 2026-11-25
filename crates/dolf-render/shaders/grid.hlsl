// DolfTerm terminal grid: one instanced quad per cell record, glyphs from a coverage atlas or
// from a colour atlas.
//
// Compiled by `cargo xtask shaders` (fxc, vs_5_0 / ps_5_0) into grid_vs.cso and grid_ps.cso,
// which are versioned; `cargo xtask shaders --check` fails if they are stale.
//
// Draw call: IA topology TRIANGLESTRIP, no vertex/index buffer, no input layout,
// DrawInstanced(4, record_count, 0, 0). Vertex v of instance i is corner (v & 1, v >> 1) of
// record i. Records are drawn in buffer order and later records overwrite earlier ones (no
// blending, no depth), which is how cursor overlays work (see CURSOR below).
//
// ---------------------------------------------------------------------------------------------
// CONTRACT WITH THE CPU SIDE (Task 5, grid.rs). Change both sides together.
// ---------------------------------------------------------------------------------------------
//
// t0: StructuredBuffer<CellRecord>, stride 16 bytes, four little-endian u32 per record:
//
//   glyph_xy   bits  0..15  atlas slot x, in CELLS (atlas pixel x = slot_x * cell_px.x)
//              bits 16..31  atlas slot y, in CELLS (atlas pixel y = slot_y * cell_px.y)
//              (a slot of the colour atlas t2 when COLOR is set, of the coverage atlas t1
//              otherwise)
//   fg_rgba    bits  0..7 R, 8..15 G, 16..23 B, 24..31 A   (A ignored, write 0xFF)
//   bg_rgba    bits  0..7 R, 8..15 G, 16..23 B, 24..31 A   (A ignored, write 0xFF)
//   pos_flags  bits  0..11  column (0..4095), zero-based
//              bits 12..23  row    (0..4095), zero-based
//              bit  24      UNDERLINE  fill rows [underline_y, underline_y + bar) with fg
//              bit  25      STRIKE     fill rows [strike_y, strike_y + bar) with fg
//              bit  26      WIDE       quad (and atlas slot) is 2 cells wide
//              bit  27      NO_GLYPH   do not sample the atlas (space, hidden text, empty cell)
//              bits 28..29  CURSOR     0 = normal cell
//                                      1 = OUTLINE overlay (1 px border of the cell)
//                                      2 = UNDERLINE bar overlay (bottom bar rows)
//                                      3 = BEAM bar overlay (leftmost bar columns)
//              bit  30      COLOR      the glyph is a colour glyph: sample the colour atlas t2
//                                      and composite it over bg, ignoring fg (underline and
//                                      strike still use fg)
//              bit  31      reserved, must be 0
//
// Filling a record from a dolf_term::RenderCell plus an atlas slot:
//   - fg/bg come from the cell (INVERSE is already applied by dolf-term; DIM/BOLD are resolved
//     into the colour or the atlas key by the CPU side).
//   - UNDERLINE/STRIKE from CellFlags::UNDERLINE / CellFlags::STRIKEOUT.
//   - WIDE from CellFlags::WIDE (the slot is then a 2-cell slot). A CellFlags::WIDE_SPACER cell
//     gets NO record: the wide quad of the previous column already covers it, and a spacer
//     record drawn after it would erase its right half. Hence there are at most cols * rows
//     cell records, plus at most one cursor overlay record (below): the buffer capacity and
//     record_count must allow cols * rows + 1.
//   - NO_GLYPH for ' ', '\0' and CellFlags::HIDDEN; glyph_xy is then ignored (write 0).
//   - COLOR when the glyph's slot is in the colour atlas (colour emoji); a colour glyph in a
//     WIDE cell has a two-cell slot, like any wide glyph.
//
// Cursor (CURSOR field):
//   - Focused block cursor: no overlay. The CPU writes the cursor cell's own record with
//     bg = cursor colour (#ededed) and fg = #000000, so the glyph is drawn in black on it.
//   - Unfocused block (OUTLINE), Underline and Beam: the CPU appends ONE extra record after all
//     the cells with the cursor's col/row, CURSOR = 1/2/3, fg = cursor colour, WIDE if the
//     cursor sits on a wide character, everything else 0. An overlay record outputs fg on the
//     pixels of its shape and discards every other pixel, so the cell underneath shows through.
//   - A cursor on a CellFlags::WIDE_SPACER cell (which has no record) is normalised to the left
//     half of its wide character: col - 1, with WIDE set on the overlay or on the recoloured
//     cell record.
//   - bar = max(underline_h, 1) px: thickness of underline, strike and the cursor bars.
//
// b0: constant buffer GridConstants (64 bytes, all float, in physical pixels). cell_px,
// origin_px, underline_y, underline_h and strike_y MUST be integer-valued (pixel-snapped): the
// pixel shader floors the in-quad position, so a fractional origin (e.g. a 12.5 px margin at
// 125 % DPI) shifts every atlas read and line by a sub-pixel and misaligns them.
//   cell_px      cell size (integer values; cells are pixel-aligned)
//   origin_px    top-left of cell (0, 0) in the render target (integer values)
//   viewport_px  render target size; the RS viewport must be exactly (0, 0, viewport_px)
//   atlas_px     atlas texture size (atlas reads outside it give zero coverage)
//   underline_y  first underline row, from the top of the cell
//   underline_h  underline thickness (also strike and cursor bar thickness)
//   strike_y     first strike-through row, from the top of the cell
//   pad          unused, write 0
//   color_atlas_px  colour atlas texture size; (0, 0) while there is no colour atlas (no read)
//   pad2         unused, write 0
//
// t1: Texture2D atlas of white-on-black coverage, DXGI_FORMAT_B8G8R8A8_UNORM (the format
//     Direct2D renders into; the SRV swizzles it, so .r/.g/.b are logical red/green/blue).
//     Grayscale antialiasing writes r = g = b; ClearType writes per-channel coverage. Never an
//     *_SRGB format: coverage must reach the shader unconverted. The pixel shader blends per
//     channel: lerp(bg, fg, coverage.rgb), in gamma space.
//
// t2: Texture2D colour atlas, DXGI_FORMAT_B8G8R8A8_UNORM with PREMULTIPLIED alpha (never
//     *_SRGB). Composited in gamma space: rgb + bg * (1 - a). Unbound (reads give 0) while the
//     renderer has no colour atlas.
//
// Pipeline state the shader relies on:
//   - render target view: a non-sRGB *_UNORM format (e.g. B8G8R8A8_UNORM), so the gamma-space
//     colours are written unconverted;
//   - rasterizer: CULL_NONE recommended (the strip winding is not part of the contract);
//     no blend state (opaque writes) and no depth/stencil;
//   - viewport equal to viewport_px (see above).
// ---------------------------------------------------------------------------------------------

cbuffer GridConstants : register(b0)
{
    float2 cell_px;
    float2 origin_px;
    float2 viewport_px;
    float2 atlas_px;
    float underline_y;
    float underline_h;
    float strike_y;
    float pad;
    float2 color_atlas_px;
    float2 pad2;
};

struct CellRecord
{
    uint glyph_xy;
    uint fg_rgba;
    uint bg_rgba;
    uint pos_flags;
};

StructuredBuffer<CellRecord> cells : register(t0);
Texture2D<float4> atlas : register(t1);
Texture2D<float4> color_atlas : register(t2);

static const uint F_UNDERLINE = 1u << 24;
static const uint F_STRIKE = 1u << 25;
static const uint F_WIDE = 1u << 26;
static const uint F_NO_GLYPH = 1u << 27;
static const uint F_COLOR = 1u << 30;
static const uint CURSOR_SHIFT = 28;
static const uint CURSOR_MASK = 3u;
static const uint CURSOR_NONE = 0;
static const uint CURSOR_OUTLINE = 1;
static const uint CURSOR_UNDERLINE = 2;
static const uint CURSOR_BEAM = 3;

struct VsOut
{
    float4 pos : SV_Position;
    // Pixel offset inside the quad, (0, 0) at its top-left corner.
    float2 local : LOCAL;
    nointerpolation uint glyph_xy : GLYPH;
    nointerpolation uint fg_rgba : FG;
    nointerpolation uint bg_rgba : BG;
    nointerpolation uint pos_flags : FLAGS;
};

float3 unpack_rgb(uint c)
{
    return float3(c & 0xffu, (c >> 8) & 0xffu, (c >> 16) & 0xffu) / 255.0;
}

VsOut vs_main(uint vid : SV_VertexID, uint iid : SV_InstanceID)
{
    CellRecord c = cells[iid];
    float2 corner = float2(vid & 1u, vid >> 1);
    float2 size = cell_px * float2((c.pos_flags & F_WIDE) ? 2.0 : 1.0, 1.0);
    float2 cell = float2(c.pos_flags & 0xfffu, (c.pos_flags >> 12) & 0xfffu);
    float2 px = origin_px + cell * cell_px + corner * size;

    VsOut o;
    o.pos = float4(px / viewport_px * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
    o.local = corner * size;
    o.glyph_xy = c.glyph_xy;
    o.fg_rgba = c.fg_rgba;
    o.bg_rgba = c.bg_rgba;
    o.pos_flags = c.pos_flags;
    return o;
}

float4 ps_main(VsOut i) : SV_Target
{
    float2 lp = floor(i.local);
    float2 size = cell_px * float2((i.pos_flags & F_WIDE) ? 2.0 : 1.0, 1.0);
    float bar = max(underline_h, 1.0);
    float3 fg = unpack_rgb(i.fg_rgba);
    uint cursor = (i.pos_flags >> CURSOR_SHIFT) & CURSOR_MASK;

    if (cursor != CURSOR_NONE)
    {
        bool hit;
        if (cursor == CURSOR_OUTLINE)
        {
            hit = lp.x < 1.0 || lp.y < 1.0 || lp.x >= size.x - 1.0 || lp.y >= size.y - 1.0;
        }
        else if (cursor == CURSOR_UNDERLINE)
        {
            hit = lp.y >= size.y - bar;
        }
        else
        {
            hit = lp.x < bar;
        }
        if (!hit)
        {
            discard;
        }
        return float4(fg, 1.0);
    }

    float3 bg = unpack_rgb(i.bg_rgba);
    float3 rgb = bg;
    if (!(i.pos_flags & F_NO_GLYPH))
    {
        float2 a = float2(i.glyph_xy & 0xffffu, i.glyph_xy >> 16) * cell_px + lp;
        if (i.pos_flags & F_COLOR)
        {
            if (all(a < color_atlas_px))
            {
                float4 c = color_atlas.Load(int3(int2(a), 0));
                rgb = c.rgb + bg * (1.0 - c.a);
            }
        }
        else if (all(a < atlas_px))
        {
            rgb = lerp(bg, fg, atlas.Load(int3(int2(a), 0)).rgb);
        }
    }
    if ((i.pos_flags & F_UNDERLINE) && lp.y >= underline_y && lp.y < underline_y + bar)
    {
        rgb = fg;
    }
    if ((i.pos_flags & F_STRIKE) && lp.y >= strike_y && lp.y < strike_y + bar)
    {
        rgb = fg;
    }
    return float4(rgb, 1.0);
}
