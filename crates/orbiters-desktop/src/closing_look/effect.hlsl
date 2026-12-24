// A menu that closes: its last picture burns, breaks into dust or dissolves into cells. Direct3D 11 (shader model 4), compiled ahead
// (`dxbc.rs`). Nothing is kept between frames: a frame is a function of the time since the menu closed, so it looks the same at any rate.
//
// Lengths are in the menu's units (a sheet is 704 across), so a grain is as large to the eyes on every part, however many pixels it has.
// Colours are premultiplied and gamma-encoded, as the overlay's pictures are; light is added with less alpha than colour.

cbuffer Params : register(b0) {
    float4 P_size;   // the target's size and the picture's, in pixels
    float4 P_place;  // where the picture lies in the target (pixels), pixels a unit, a number of its own for this closing
    float4 P_field;  // where the picture's corner lies in the whole menu, and the whole menu's size (units): several pictures go as one
    float4 P_time;   // seconds since it closed, how long it takes, 1 fire 2 dust 3 cells, grains across
    float4 P_color;  // the fire's or the lines' colour (gamma-encoded), a grain's size in units
    float4 P_lean;   // which way the hand's movement bends the flames (units), and the most that what flies off lags
    float4 P_moved[64]; // how far each place is that let go at a moment from the closing (first) to now (last): `moves.rs`
};
Texture2D<float4> picture : register(t0);

// ------------------------------------------------------------------ chance and noise

uint mixed(uint3 v) {
    uint h = (v.x * 0x8da6b343u) ^ (v.y * 0xd8163841u) ^ (v.z * 0xcb1ab31fu);
    h = (h ^ (h >> 15)) * 0x2c1b3c6du;
    h = (h ^ (h >> 12)) * 0x297a2d39u;
    return h ^ (h >> 15);
}

// Four numbers from 0 to 1 for a place of a grid.
float4 chance4(int2 c, uint salt) {
    uint h = mixed(uint3(asuint(c.x), asuint(c.y), salt + (uint)P_place.w));
    uint k = h * 0x9e3779b1u;
    return float4(h & 0xffffu, h >> 16, k & 0xffffu, k >> 16) / 65535.0;
}

float chance(int2 c, uint salt) {
    return (float)(mixed(uint3(asuint(c.x), asuint(c.y), salt + (uint)P_place.w)) & 0xffffu) / 65535.0;
}

// Smooth noise, 0 to 1 about 0.5, about one wave a unit of `p`: slopes at the grid's points, so that nothing of the grid is seen.
float slope(int2 c, float2 f, uint salt) {
    float a = chance(c, salt) * 6.2831853;
    float s, o;
    sincos(a, s, o);
    return dot(float2(o, s), f);
}

float noise(float2 p, uint salt) {
    float2 c = floor(p);
    float2 f = p - c;
    float2 w = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    int2 i = (int2)c;
    float top = lerp(slope(i, f, salt), slope(i + int2(1, 0), f - float2(1.0, 0.0), salt), w.x);
    float low = lerp(slope(i + int2(0, 1), f - float2(0.0, 1.0), salt), slope(i + int2(1, 1), f - float2(1.0, 1.0), salt), w.x);
    return saturate(0.5 + 0.72 * lerp(top, low, w.y));
}

// ------------------------------------------------------------------ light

float3 linear_of(float3 c) { return pow(max(c, 0.0), 2.2); }
float3 gamma_of(float3 c) { return pow(max(c, 0.0), 1.0 / 2.2); }

// What glows with `heat` in the chosen colour: deep and dim, the colour itself, then towards white, as hot things do in every colour.
float3 glow(float heat) {
    float3 c = linear_of(P_color.rgb);
    float most = max(max(c.r, c.g), max(c.b, 0.001));
    // No channel is quite dark, so that the hottest is white whatever the colour.
    float3 body = max(c / most, 0.035);
    return 1.0 - exp(-body * body * heat * 0.35 - body * heat * 0.65);
}

// `under` with light added on it, premultiplied; `solid`: how much of the world behind the light hides.
float4 lit(float4 under, float3 light, float solid) {
    float strength = max(max(light.r, light.g), light.b);
    float hides = saturate(strength * solid);
    float3 rgb = gamma_of(linear_of(under.rgb) * (1.0 - hides) + light);
    return float4(min(rgb, 1.0), under.a + (1.0 - under.a) * hides);
}

float4 picture_at(float2 px) {
    if (px.x < 0.0 || px.y < 0.0 || px.x >= P_size.z || px.y >= P_size.w) return 0.0;
    return picture.Load(int3((int2)px, 0));
}

// ------------------------------------------------------------------ fire

float fuel_rough() { return min(max(P_field.z, P_field.w) * 0.34, 230.0); }

// How long the fire takes to reach a place, as a length: from the lower left corner upwards, unevenly.
float fuel(float2 p) {
    float along = (P_field.w - p.y) * 0.88 + p.x * 0.30;
    float n = (noise(p / 150.0, 11) - 0.5) + (noise(p / 52.0, 12) - 0.5) * 0.55 + (noise(p / 19.0, 13) - 0.5) * 0.24 + (noise(p / 7.0, 17) - 0.5) * 0.085;
    return along + n * fuel_rough();
}

// How far the fire has come (the same length) after `seconds`.
float burnt_to(float seconds) {
    float k = seconds / (P_time.y * 0.88);
    float most = P_field.w * 0.88 + P_field.z * 0.30;
    float rough = fuel_rough() * 0.42;
    return lerp(-rough, most + rough * 0.6, k * (0.94 + 0.06 * k));
}

float4 fire(float2 p, float2 px) {
    float t = P_time.x;
    // Far from the edge on both sides, whatever the noise says: nothing to reckon (most of the picture, most of the time).
    float far_ = (P_field.w - p.y) * 0.88 + p.x * 0.30 - burnt_to(t);
    float rough = fuel_rough() * 0.94;
    float4 own = picture_at(px);
    // Moved up, flames hang below the edge as well: as far as this.
    float hang = min(max(P_lean.y, 0.0) * 1.1, 80.0);
    if (far_ > rough + 75.0) return own;
    if (far_ < -rough - 14.0 - hang) return 0.0;
    float left = fuel(p) - burnt_to(t);
    if (left > 75.0) return own;
    if (left < -14.0 - hang) return 0.0;
    float4 c = own;
    float heat = 0.0;
    float live = 0.35 + 1.3 * noise(p / 27.0 + float2(0.0, t * 3.0), 15);
    if (left > 0.0) {
        // Not burnt yet: scorched brown, then black, before the edge.
        float near_ = left + (noise(p / 9.0, 14) - 0.5) * 16.0;
        float brown = 1.0 - smoothstep(6.0, 62.0, near_);
        float black = 1.0 - smoothstep(3.0, 32.0, near_);
        float grey = dot(c.rgb, float3(0.3, 0.55, 0.15));
        c = float4(lerp(c.rgb, grey * float3(0.60, 0.38, 0.24), brown * 0.85) * (1.0 - black * 0.96), c.a);
        // The edge itself, a thin line of heat brighter here and there, and what still glows in the black behind it.
        heat = 16.0 * live * exp(-left / 1.5) + 1.5 * live * exp(-left / 5.5);
        float crumb = chance((int2)floor(p / 1.7), 16);
        heat += smoothstep(0.90, 1.0, crumb) * 5.0 * live * exp(-left / 9.0);
    } else {
        // Burnt: nothing left but the light at the edge.
        c = 0.0;
        heat = 16.0 * live * exp(left / 0.8) + 0.5 * live * exp(left / 3.5);
    }
    heat *= own.a;
    // Flames stand on the edge and reach up over what is not burnt yet (and over the menu's top), torn as they rise.
    float sway = (noise(float2(p.x / 30.0, p.y / 44.0 + t * 5.0), 21) - 0.5) * 40.0;
    // The hand's movement bends them back, more the higher they are, and fans them; moved up they are pressed down, moved down they stretch.
    // How high is taken from the edge's large shape: along its small ones the flames would curl round them.
    float high = (P_field.w - p.y) * 0.88 + p.x * 0.30 + (noise(p / 150.0, 11) - 0.5) * fuel_rough() - burnt_to(t);
    float x = p.x + sway * saturate(left / 40.0) - P_lean.x * clamp(high / 42.0, 0.0, 1.4);
    float tall = 9.0 + 74.0 * pow(noise(float2(x / 21.0, t * 4.2), 22), 1.6);
    tall = min(tall * clamp(1.0 - P_lean.y / 70.0, 0.45, 1.7) * (1.0 + abs(P_lean.x) / 110.0), 84.0);
    float up = max(left, 0.0) / tall;
    if (up < 1.0 && left > -3.0) {
        float foot = picture_at(px + float2(x - p.x, max(left, 0.0) * 1.05 + 2.0) * P_place.z).a;
        // Blown out over the menu's side, it is there only as long as the side burns where it comes from.
        float out_ = max(-p.x, p.x - P_field.z);
        if (out_ > 0.0 && abs(P_lean.x) > 1.0) {
            float2 from_ = float2(clamp(p.x, 0.0, P_field.z), p.y + out_ * 42.0 / abs(P_lean.x));
            foot *= 1.0 - smoothstep(20.0, 55.0, fuel(from_) - burnt_to(t));
        }
        float tongue = noise(float2(x / 6.5, p.y / 30.0 + t * 11.0), 23) * 0.62 + noise(float2(x / 14.0, p.y / 46.0 + t * 7.0), 24) * 0.38;
        float body = smoothstep(0.30 + 0.42 * up, 0.62 + 0.42 * up, tongue + 0.16 * (1.0 - up));
        heat += foot * body * (1.0 - up) * (1.0 - up) * 3.6;
    }
    // Moved up, the fire trails below what still burns.
    float under = max(-left, 0.0);
    if (hang > 1.0 && left < 0.0 && under < hang) {
        x = p.x + sway * saturate(under / 40.0) - P_lean.x * clamp(-high / 42.0, 0.0, 1.4);
        float low = under / max(hang * (0.35 + 0.65 * noise(float2(x / 21.0, t * 4.2), 25)), 1.0);
        if (low < 1.0) {
            float foot = picture_at(px + float2(x - p.x, -(under * 1.05 + 2.0)) * P_place.z).a;
            float tongue = noise(float2(x / 6.5, p.y / 30.0 - t * 11.0), 23) * 0.62 + noise(float2(x / 14.0, p.y / 46.0 - t * 7.0), 24) * 0.38;
            float body = smoothstep(0.30 + 0.42 * low, 0.62 + 0.42 * low, tongue + 0.16 * (1.0 - low));
            heat += foot * body * (1.0 - low) * (1.0 - low) * 3.6 * saturate(hang / 20.0);
        }
    }
    return lit(c, glow(heat * (1.0 - smoothstep(P_time.y * 0.9, P_time.y, t))), 0.80);
}

// ------------------------------------------------------------------ dust

// When a grain leaves, in seconds: from the upper right to the lower left, the edge between them ragged.
float leaves(int2 c, float2 p) {
    float2 all_ = P_field.zw;
    float along = ((all_.x - p.x) * 0.92 + p.y * 0.38) / (all_.x * 0.92 + all_.y * 0.38);
    float rough = (noise(p / 110.0, 31) - 0.5) * 0.34 + (noise(p / 34.0, 32) - 0.5) * 0.15 + (noise(p / 11.0, 34) - 0.5) * 0.06;
    float own = chance(c, 33);
    return max(0.0, (along * 0.92 + 0.04 + rough) * P_time.y * 0.55 + own * own * own * 0.085);
}

float2 grain_middle(int2 c) { return ((float2)c + 0.5) * P_color.w * P_place.z; }

float4 dust(float2 px) {
    float4 c = picture_at(px);
    if (c.a <= 0.0) return 0.0;
    int2 g = (int2)floor(px / (P_color.w * P_place.z));
    return P_time.x >= leaves(g, P_field.xy + grain_middle(g) / P_place.z) ? 0.0 : c;
}

// ------------------------------------------------------------------ cells

float4 cells(float2 p, float2 px) {
    float t = P_time.x;
    float2 way = float2(0.94, 0.22);
    float most = dot(P_field.zw, way);
    float sweep = P_time.y * 0.72;
    float4 whole = picture_at(px);
    // A thin line of light goes over the menu; the cells come apart behind it.
    float line_at = t / sweep * (most + 24.0) - 6.0;
    float ahead = dot(p, way) - line_at;
    const float side = 13.0;
    int2 id = (int2)floor(p / side);
    float2 middle = ((float2)id + 0.5) * side;
    float4 own = chance4(id, 42);
    // Neighbours go together, in patches, and each a little by itself.
    float together = noise(middle / 58.0, 43);
    float begins = (dot(middle, way) + 6.0) / (most + 24.0) * sweep + 0.055 * together + 0.035 * own.x;
    float age = (t - begins) / (P_time.y * 0.20);
    float trail = 1.3 * exp(min(ahead, 0.0) / 0.9) + 0.07 * exp(min(ahead, 0.0) / 20.0);
    float2 off = abs(p - middle);
    float reach = max(off.x, off.y);
    float fine = 1.0 / P_place.z;
    // The grid shows before it opens.
    float grid = saturate(1.0 - (side * 0.5 - reach) / max(fine, 0.6));
    float4 before = lit(whole, glow(trail + grid * smoothstep(-0.45, 0.0, age) * 0.30) * whole.a, 0.5);
    // The line lights up: the first picture is the menu as it was.
    float4 line_ = lit(whole, glow(2.6 * exp(-max(ahead, 0.0) / 0.7) + 0.20 * exp(-max(ahead, 0.0) / 13.0)) * whole.a * saturate(t / 0.045), 0.6);
    // Then each draws in to its middle, inside a thin outline of light.
    age = saturate(age);
    float shut = age * age * (3.0 - 2.0 * age);
    float half_ = side * 0.5 * (1.0 - shut);
    float body = saturate((half_ - reach) / fine + 0.5);
    float grey = dot(whole.rgb, float3(0.3, 0.55, 0.15));
    float turned = smoothstep(0.0, 0.7, age);
    float4 c = float4(whole.rgb * (1.0 - 0.55 * turned), whole.a * (1.0 - 0.25 * turned)) * body;
    float held = picture_at((middle - P_field.xy) * P_place.z).a;
    float rim = saturate(1.0 - (abs(reach - half_ + 0.25) - 0.12) / max(fine, 0.55));
    float bright = 0.16 + 1.5 * own.y * own.y * own.y;
    float light = body * whole.a * (0.05 + 0.55 * grey) * turned + rim * held * bright * (1.0 - smoothstep(0.6, 1.0, age)) + trail * body * whole.a;
    float4 opened = age >= 1.0 ? 0.0 : lit(c, glow(light), 0.6);
    return ahead > 0.0 ? line_ : age <= 0.0 ? before : opened;
}

// ------------------------------------------------------------------ the picture

float4 vs_picture(uint i : SV_VertexID) : SV_Position {
    float2 uv = float2((i << 1) & 2, i & 2);
    return float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
}

float4 ps_picture(float4 at : SV_Position) : SV_Target {
    float2 px = at.xy - P_place.xy;
    float2 p = P_field.xy + px / P_place.z;
    if (P_time.z < 1.5) return fire(p, px);
    if (P_time.z < 2.5) return dust(px);
    return cells(p, px);
}

// ------------------------------------------------------------------ what flies off: grains of dust, embers

struct Grain {
    float4 at : SV_Position;
    float2 off : OFF;      // from its middle, -1 to 1
    float2 from_ : FROM;   // the picture's pixel under it at first
    float2 look : LOOK;    // how round it is, how much of it is left
    nointerpolation float4 color : COLOR;
};

Grain nowhere() {
    Grain g;
    g.at = float4(2.0, 2.0, 0.0, 1.0);
    g.off = 0.0;
    g.from_ = 0.0;
    g.look = 0.0;
    g.color = 0.0;
    return g;
}

float4 on_target(float2 px) {
    float2 uv = (px + P_place.xy) / P_size.xy;
    return float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
}

// Nothing is cut at the target's edge: it is gone before.
float before_edge(float2 px, float long_) {
    float2 at = px + P_place.xy;
    float d = min(min(at.x, at.y), min(P_size.x - at.x, P_size.y - at.y)) / P_place.z - long_;
    return smoothstep(1.0, 14.0, d);
}

// How far what let go of the picture's `middle` (pixels) at `then` lags now, in units: the menu went on with the hand, and it did not quite.
float2 lags(float2 middle, float then) {
    float k = saturate(then / max(P_time.x, 0.0001)) * 31.0;
    uint i = min((uint)k, 30u);
    float3 q = float3((middle + P_place.xy - P_size.xy * 0.5) / P_place.z, 1.0);
    float3 right = lerp(P_moved[i * 2].xyz, P_moved[i * 2 + 2].xyz, k - (float)i);
    float3 down = lerp(P_moved[i * 2 + 1].xyz, P_moved[i * 2 + 3].xyz, k - (float)i);
    float2 d = float2(dot(right, q), dot(down, q));
    return d / sqrt(1.0 + dot(d, d) / (P_lean.z * P_lean.z));
}

// All that still flies fades out before the end, so that nothing is there one moment and gone the next.
float before_end() { return 1.0 - smoothstep(0.80, 0.985, P_time.x / P_time.y); }

Grain vs_grain(uint v : SV_VertexID, uint n : SV_InstanceID) {
    float2 corner = float2(v & 1, v >> 1) * 2.0 - 1.0;
    float t = P_time.x;
    Grain g;
    if (P_time.z > 1.5) {
        uint across = (uint)P_time.w;
        int2 c = int2(n % across, n / across);
        float2 middle = grain_middle(c);
        float4 color = picture_at(middle);
        if (color.a < 0.02) return nowhere();
        float2 p = P_field.xy + middle / P_place.z;
        float4 own = chance4(c, 51);
        float4 more = chance4(c, 52);
        float age = t - leaves(c, p);
        float life = 0.20 + 0.25 * own.x;
        if (age <= 0.0 || age >= life) return nowhere();
        float k = age / life;
        // The wind takes it: slowly at first, to the upper right, in swirls its neighbours share.
        float gone = age * age / (age + 0.10);
        float share = noise(p / 46.0 + float2(t * 1.2, 0.0), 53);
        float rise = noise(p / 58.0 + float2(3.0, t * 1.2), 54) - 0.5;
        float2 fine = float2(noise(p / 13.0 + t * 2.0, 55), noise(p / 13.0 + 5.0 - t * 2.0, 56)) - 0.5;
        float speed = 150.0 + 560.0 * share * share + 300.0 * own.y * own.y * own.y;
        float2 wind = float2(1.0, -0.30) * speed + float2(0.0, 620.0 * rise) + fine * 190.0 + (own.zw - 0.5) * 80.0;
        float2 px = middle + (wind * gone + lags(middle, t - age)) * P_place.z;
        // Smaller as it goes, no two alike, a few of them flakes.
        float flake = 1.0 + 0.9 * step(0.94, more.x);
        float size = P_color.w * 0.56 * lerp(1.0, (0.50 + 0.38 * more.y) * flake, smoothstep(0.0, 0.35, k)) * (1.0 - 0.45 * smoothstep(0.55, 1.0, k));
        float left = (1.0 - smoothstep(0.62, 1.0, k)) * before_edge(px, 0.0) * before_end();
        // Its colour turns to ash, light enough to be seen before a dark world.
        float grey = dot(color.rgb, float3(0.3, 0.55, 0.15));
        float3 ash = lerp(grey.xxx, float3(0.52, 0.47, 0.43) * color.a, 0.60) * (0.62 + 0.75 * more.z);
        g.at = on_target(px + corner * size * P_place.z);
        g.off = corner;
        g.from_ = middle + corner * size * P_place.z;
        g.look = float2(smoothstep(0.03, 0.25, k), left);
        g.color = float4(lerp(color.rgb, min(ash, color.a), 0.80 * smoothstep(0.3, 0.9, k)), color.a);
        return g;
    }
    // An ember: it comes off where the fire passes, rises, sways and dies.
    float4 own = chance4(int2(n, 7), 61);
    float4 more = chance4(int2(n, 8), 62);
    // The hand's movement fans the fire: more come off, and live longer.
    float fanned = saturate(length(P_lean.xy) / 60.0);
    float there = n < 130u ? 1.0 : saturate((fanned * 100.0 - (float)(n - 130u)) / 10.0);
    if (there <= 0.0) return nowhere();
    float2 middle = own.xy * P_size.zw;
    float2 p = P_field.xy + middle / P_place.z;
    if (picture_at(middle).a < 0.3) return nowhere();
    // When the fire was here: found from how far it is past, at its speed now.
    float past = burnt_to(t) - fuel(p);
    float pace = (burnt_to(t) - burnt_to(t - 0.05)) / 0.05;
    float age = past / max(pace, 1.0);
    float life = (0.10 + 0.26 * own.z * own.z) * (1.0 + 0.6 * fanned);
    if (age <= 0.0 || age >= life) return nowhere();
    float k = age / life;
    float phase = own.w * 6.283;
    float2 up = float2((more.x - 0.5) * 110.0 + 34.0 * sin(phase + age * 17.0), -(70.0 + 260.0 * more.y));
    float2 lag = lags(middle, t - age);
    float2 px = middle + (up * age + lag) * P_place.z;
    float2 way = normalize(up + float2(34.0 * cos(phase + age * 17.0), 0.0) + 1.6 * lag / max(age, 0.03));
    float size = (0.85 + 1.25 * more.z * more.z) * (1.0 - 0.55 * k);
    // Some are streaks along their way, as long as they are fast.
    float streak = min(length(lag) / max(age, 0.05) * 0.012, 9.0) * smoothstep(0.35, 0.85, more.w);
    float2 along = way * corner.y * (size * 1.9 + streak) + float2(-way.y, way.x) * corner.x * size;
    float flicker = 0.65 + 0.35 * sin(phase * 3.0 + t * 58.0);
    g.at = on_target(px + along * 2.0 * P_place.z);
    g.off = corner * 2.0;
    g.from_ = 0.0;
    g.look = float2(2.0, (1.0 - smoothstep(0.7, 1.0, k)) * before_edge(px, 2.0 * streak) * before_end() * there);
    g.color = float4((14.0 * (1.0 - k) * (1.0 - k) + 1.0) * flicker, 0.0, 0.0, 0.0);
    return g;
}

float4 ps_grain(Grain g) : SV_Target {
    if (g.look.x > 1.5) {
        // An ember: a hot middle in its own light.
        float d = dot(g.off, g.off);
        float heat = g.color.x * (exp(-d * 2.6) + 0.10 * exp(-d * 0.9)) * g.look.y * smoothstep(4.0, 2.2, d);
        return lit(0.0, glow(heat), 0.72);
    }
    float4 c = lerp(picture_at(g.from_), g.color, smoothstep(0.0, 0.6, g.look.x));
    // Square as it was cut, then round.
    float d = lerp(max(abs(g.off.x), abs(g.off.y)), length(g.off), g.look.x);
    float shape = lerp(1.0, 1.0 - smoothstep(0.62, 1.0, d), g.look.x);
    return c * shape * g.look.y;
}

// ------------------------------------------------------------------ several parts made one picture

// P_size: the whole picture's size, the part's; P_place: the part's corner and size in the whole (pixels); P_time.x: its alpha.
float4 vs_part(uint v : SV_VertexID) : SV_Position {
    float2 uv = (P_place.xy + float2(v & 1, v >> 1) * P_place.zw) / P_size.xy;
    return float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
}

float4 ps_part(float4 at : SV_Position) : SV_Target {
    float2 px = (at.xy - P_place.xy) / P_place.zw * P_size.zw - 0.5;
    int2 most = (int2)P_size.zw - 1;
    float2 c = floor(px);
    float2 f = px - c;
    int2 a = clamp((int2)c, 0, most);
    int2 b = clamp((int2)c + 1, 0, most);
    float4 top = lerp(picture.Load(int3(a, 0)), picture.Load(int3(b.x, a.y, 0)), f.x);
    float4 low = lerp(picture.Load(int3(a.x, b.y, 0)), picture.Load(int3(b, 0)), f.x);
    return lerp(top, low, f.y) * P_time.x;
}
