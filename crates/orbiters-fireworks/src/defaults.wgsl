// What a variant has where it writes nothing of its own. Each function here is left out where the variant's file has one of its name.

fn plan(o: Orb) -> Orb { return o; }
fn fly(o: Orb, x: f32) -> vec3f { return bow(o, x); }
fn head(o: Orb, part: u32) -> Spark { return orb_spark(o, part); }
fn trail(o: Orb, j: u32, n: u32) -> Spark { return trail_spark(o, j, n); }
fn dust(o: Orb, j: u32, n: u32) -> Spark { return dust_spark(o, j, n); }
fn spark(i: u32) -> Spark { return none(); }
fn puff(i: u32) -> Puff { return no_puff(); }
fn flash(o: Orb) -> Puff { return usual_flash(o); }
fn lamp(o: Orb) -> Lamp { return usual_lamp(o); }
fn look(shape: u32, q: vec2f, color: vec3f, cover: f32, extra: vec2f) -> vec4f { return vec4f(0.0); }
fn extra(i: u32) -> Spark { return none(); }
fn breath() -> vec2f { return vec2f(0.0); }
fn palette(x: f32) -> vec3f { return festive(x); }
