// The hand player's video over the card on the avatar's screen, in VRChat's window on the desktop: a flat picture seen in perspective, with soft edges.
// Direct3D 11 (shader model 4), compiled ahead (`hand_dxbc.rs`). Colours are premultiplied and gamma-encoded, as the window's are.

cbuffer Params : register(b0) {
    float4 P_across; // a pixel of the window (x, y, 1) to its place on the screen (0 to 1), three rows
    float4 P_down;
    float4 P_near;
    float4 P_fit;    // how much of the picture's own width and height the screen's takes (1 or more), and how opaque it is
};
Texture2D<float4> picture : register(t0);
SamplerState smooth_ : register(s0);

float4 vs_hand(uint id : SV_VertexID) : SV_Position {
    float2 at = float2((id << 1) & 2, id & 2);
    return float4(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.0, 1.0);
}

float4 ps_hand(float4 pos : SV_Position) : SV_Target {
    float3 p = float3(pos.xy, 1.0);
    float3 q = float3(dot(P_across.xyz, p), dot(P_down.xyz, p), dot(P_near.xyz, p));
    float2 at = q.xy / max(q.z, 1e-6);
    // How much of this pixel the screen covers, from how fast its place changes from one pixel to the next.
    float2 step_ = max(fwidth(at), 1e-6);
    float2 in_ = saturate(min(at, 1.0 - at) / step_ + 0.5);
    float cover = q.z > 0.0 ? in_.x * in_.y * P_fit.z : 0.0;
    float2 s = (at - 0.5) * P_fit.xy + 0.5;
    float3 c = picture.SampleLevel(smooth_, s, 0.0).rgb;
    // Black beside a picture that is not as wide or as high as the screen.
    c *= (all(s >= 0.0) && all(s <= 1.0)) ? 1.0 : 0.0;
    return float4(c * cover, cover);
}
