//! `EntityModel.setupAnim` ports for the animals and monsters whose models
//! have no species file of their own (goat, polar bear, panda, llama, turtle,
//! strider, snow golem, silverfish, endermite, parrot, bee, bat, armadillo,
//! axolotl, frog, rabbit, fox). Each reads the render-state values vanilla's
//! renderer extracts, as plain structs so the differential harness can set
//! them directly; `from_mob` adapters fill them from what a `Mob` tracks.
use super::{
    Mob, Species,
    anim::{Poses, State, quadruped},
    keyframes::{Animation, AnimationState},
};
use horizon_core::geometry::trig::Mth;
use std::{collections::HashMap, f64::consts::PI};

pub type Animations = HashMap<String, Animation>;
const FPI: f32 = PI as f32;
/// `(float) (Math.PI / n)` and friends, evaluated in double like Java.
#[inline(always)]
fn rad(v: f64) -> f32 {
    v as f32
}
#[inline(always)]
fn lerp(a: f32, p: f32, q: f32) -> f32 {
    p + a * (q - p)
}
/// `Mth.rotLerpRad`.
#[inline]
fn rot_lerp_rad(a: f32, from: f32, to: f32) -> f32 {
    let mut diff = to - from;
    while diff < -FPI {
        diff += rad(PI * 2.0);
    }
    while diff >= FPI {
        diff -= rad(PI * 2.0);
    }
    from + a * diff
}
#[inline]
fn head_look(p: &mut Poses, s: &State) {
    let h = p.get("head");
    h[3] = s.x_rot.to_radians();
    h[4] = s.y_rot.to_radians();
}
/// `KeyframeAnimation.apply(AnimationState, ageInTicks)`.
#[inline]
fn run(animations: &Animations, name: &str, state: &AnimationState, s: &State, p: &mut Poses) {
    if let (Some(ms), Some(a)) = (state.millis(s.age), animations.get(name)) {
        a.apply(ms, 1.0, p);
    }
}
#[inline]
fn walk(animations: &Animations, name: &str, s: &State, factor: f32, scale: f32, p: &mut Poses) {
    if let Some(a) = animations.get(name) {
        a.apply_walk(s.pos, s.speed, factor, scale, p);
    }
}
#[inline(always)]
fn adds(p: &mut Poses, part: &str, i: usize, v: f32) {
    p.get(part)[i] += v;
}

// ---- goat -----------------------------------------------------------------
#[derive(Clone, Copy, Debug)]
pub struct Goat {
    pub left_horn: bool,
    pub right_horn: bool,
    pub ramming_x_head_rot: f32,
}
impl Goat {
    pub fn from_mob(m: &Mob) -> Self {
        Self {
            left_horn: !m.extra.lost_horns[0],
            right_horn: !m.extra.lost_horns[1],
            ramming_x_head_rot: super::goat::ramming_x_head_rot(m),
        }
    }
}
/// `GoatModel` / `BabyGoatModel.setupAnim`.
pub fn goat(p: &mut Poses, s: &State, g: &Goat) {
    quadruped(p, s);
    p.visible("left_horn", g.left_horn);
    p.visible("right_horn", g.right_horn);
    if g.ramming_x_head_rot != 0.0 {
        p.xrot("head", g.ramming_x_head_rot);
    } else if s.baby {
        p.xrot("head", rad(PI / 8.0));
    }
}

// ---- polar bear -----------------------------------------------------------
/// `PolarBearModel.setupAnim`.
pub fn polar_bear(p: &mut Poses, s: &State, stand_scale: f32) {
    quadruped(p, s);
    let stand = stand_scale * stand_scale;
    let age_scale = if s.baby { 0.5 } else { 1.0 };
    {
        let b = p.get("body");
        b[3] += -(stand * FPI * 0.35);
        b[1] += stand * age_scale * 2.0;
    }
    let (y, z) = {
        let r = p.get("right_front_leg");
        r[1] += -(stand * age_scale * 20.0);
        r[2] += stand * age_scale * 4.0;
        r[3] += -(stand * FPI * 0.45);
        (r[1], r[2])
    };
    {
        let l = p.get("left_front_leg");
        l[1] = y;
        l[2] = z;
        l[3] -= stand * FPI * 0.45;
    }
    let h = p.get("head");
    h[1] += -(stand * 24.0);
    h[2] += stand * 13.0;
    h[3] += stand * FPI * 0.15;
}

// ---- panda ----------------------------------------------------------------
#[derive(Clone, Copy, Debug, Default)]
pub struct Panda {
    pub unhappy: bool,
    pub sneezing: bool,
    pub sneeze_time: i32,
    pub eating: bool,
    pub scared: bool,
    pub sit_amount: f32,
    pub lie_on_back_amount: f32,
    pub roll_amount: f32,
}
/// `PandaModel` / `BabyPandaModel.setupAnim`.
pub fn panda(p: &mut Poses, s: &State, st: &Panda) {
    quadruped(p, s);
    let age = s.age;
    if st.unhappy {
        let s06 = 0.35 * (0.6 * age).msin();
        let h = p.get("head");
        h[4] = s06;
        h[5] = s06;
        let s03 = (0.3 * age).msin();
        p.xrot("right_front_leg", -0.75 * s03);
        p.xrot("left_front_leg", 0.75 * s03);
    } else {
        p.zrot("head", 0.0);
    }
    if st.sneezing {
        if st.sneeze_time < 15 {
            p.xrot("head", rad(-PI / 4.0) * st.sneeze_time as f32 / 14.0);
        } else if st.sneeze_time < 20 {
            let pos = ((st.sneeze_time - 15) / 5) as f32;
            p.xrot("head", rad(-PI / 4.0) + rad(PI / 4.0) * pos);
        }
    }
    if st.sit_amount > 0.0 {
        let a = st.sit_amount;
        if s.baby {
            let b = p.get("body");
            b[3] = rot_lerp_rad(a, b[3], rad(PI / 18.0));
            b[2] = lerp(a, b[2], -1.5);
        } else {
            let b = p.get("body");
            b[3] = rot_lerp_rad(a, b[3], 1.740_796_3);
        }
        let eat_sin = if st.eating { (age * 0.6).msin() } else { 0.0 };
        {
            let h = p.get("head");
            if s.baby {
                h[2] = lerp(a, h[2], -11.5);
                h[1] = lerp(a, h[1], 17.5);
            } else {
                h[3] = rot_lerp_rad(a, h[3], rad(PI / 2.0));
            }
            if st.eating {
                h[3] = rad(PI / 2.0) + 0.2 * eat_sin;
            }
            if st.scared {
                h[3] = 2.170_796_4;
            }
        }
        for (part, baby_z, zrot, front) in [
            ("right_front_leg", -5.0, -0.270_796_42, true),
            ("left_front_leg", -5.0, 0.270_796_42, true),
            ("right_hind_leg", 3.0, 0.570_796_4, false),
            ("left_hind_leg", 3.0, -0.570_796_4, false),
        ] {
            let l = p.get(part);
            if s.baby {
                l[2] = lerp(a, l[2], baby_z);
            }
            l[5] = zrot;
            if front {
                if st.eating {
                    l[3] = -0.4 - 0.2 * eat_sin;
                }
                if st.scared {
                    l[3] = -0.9;
                }
            }
        }
    } else {
        for leg in [
            "right_hind_leg",
            "left_hind_leg",
            "right_front_leg",
            "left_front_leg",
        ] {
            p.zrot(leg, 0.0);
        }
    }
    if st.lie_on_back_amount > 0.0 {
        let s15 = (age * 0.15).msin();
        let s25 = (age * 0.25).msin();
        p.xrot("right_hind_leg", -0.6 * s15);
        p.xrot("left_hind_leg", 0.6 * s15);
        p.xrot("right_front_leg", 0.3 * s25);
        p.xrot("left_front_leg", -0.3 * s25);
        let h = p.get("head");
        h[3] = rot_lerp_rad(st.lie_on_back_amount, h[3], rad(PI / 2.0));
    }
    if st.roll_amount > 0.0 {
        let h = p.get("head");
        h[3] = rot_lerp_rad(st.roll_amount, h[3], 2.056_194_5);
        let s5 = (age * 0.5).msin();
        p.xrot("right_hind_leg", -0.5 * s5);
        p.xrot("left_hind_leg", 0.5 * s5);
        p.xrot("right_front_leg", 0.5 * s5);
        p.xrot("left_front_leg", -0.5 * s5);
    }
}

// ---- llama ----------------------------------------------------------------
/// `LlamaModel.setupAnim`.
pub fn llama(p: &mut Poses, s: &State, has_chest: bool) {
    quadruped(p, s);
    p.visible("right_chest", has_chest);
    p.visible("left_chest", has_chest);
}

// ---- turtle ---------------------------------------------------------------
#[derive(Clone, Copy, Debug, Default)]
pub struct Turtle {
    pub on_land: bool,
    pub laying_egg: bool,
    pub has_egg: bool,
}
/// `TurtleModel` / `AdultTurtleModel.setupAnim`.
pub fn turtle(p: &mut Poses, s: &State, t: &Turtle) {
    quadruped(p, s);
    let (pos, speed) = (s.pos, s.speed);
    if t.on_land {
        let lay = if t.laying_egg { 4.0 } else { 1.0 };
        let amp = if t.laying_egg { 2.0 } else { 1.0 };
        let swing = pos * 5.0;
        let front = (lay * swing).mcos();
        let hind = swing.mcos();
        p.yrot("right_front_leg", -front * 8.0 * speed * amp);
        p.yrot("left_front_leg", front * 8.0 * speed * amp);
        p.yrot("right_hind_leg", -hind * 3.0 * speed);
        p.yrot("left_hind_leg", hind * 3.0 * speed);
    } else {
        let scale = 0.5 * speed;
        let swing = (pos * 0.6662 * 0.6).mcos() * scale;
        p.xrot("right_hind_leg", swing);
        p.xrot("left_hind_leg", -swing);
        p.zrot("right_front_leg", -swing);
        p.zrot("left_front_leg", swing);
    }
    if !s.baby {
        p.visible("egg_belly", t.has_egg);
        if t.has_egg {
            adds(p, "root", 1, -1.0);
        }
    }
}

// ---- strider --------------------------------------------------------------
/// `StriderModel` / `AdultStriderModel` / `BabyStriderModel.setupAnim`.
pub fn strider(p: &mut Poses, s: &State, ridden: bool) {
    let pos = s.pos;
    let speed = s.speed.min(0.25);
    let p15 = pos * 1.5;
    let p075 = pos * 1.5 * 0.5;
    let sin_p075 = p075.msin();
    let sin_p075_pi = (p075 + FPI).msin();
    let cos_p075 = p075.mcos();
    let cos_p075_pi = (p075 + FPI).mcos();
    let cos_p15 = p15.mcos();
    {
        let b = p.get("body");
        if !ridden {
            b[3] = s.x_rot.to_radians();
            b[4] = s.y_rot.to_radians();
        } else {
            b[3] = 0.0;
            b[4] = 0.0;
        }
        b[5] = 0.1 * p15.msin() * 4.0 * speed;
        if !s.baby {
            b[1] = 2.0 - 2.0 * cos_p15 * 2.0 * speed;
        } else {
            b[1] = 17.25 - 1.0 * cos_p15 * 2.0 * speed;
        }
    }
    let leg_y = if !s.baby { 8.0 } else { 20.0 };
    {
        let l = p.get("left_leg");
        l[3] = sin_p075 * 2.0 * speed;
        l[5] = rad(PI / 18.0) * cos_p075 * speed;
        l[1] = leg_y + 2.0 * sin_p075_pi * 2.0 * speed;
    }
    {
        let r = p.get("right_leg");
        r[3] = sin_p075_pi * 2.0 * speed;
        r[5] = rad(PI / 18.0) * cos_p075_pi * speed;
        r[1] = leg_y + 2.0 * sin_p075 * 2.0 * speed;
    }
    let flow = (p15 + FPI).mcos() * speed;
    let b0 = 0.1 * (s.age * 0.4).msin();
    let b1 = 0.1 * (s.age * 0.2).msin();
    let b2 = 0.05 * (s.age * -0.4).msin();
    if !s.baby {
        for (name, base, df, db) in [
            ("right_top_bristle", -0.872_664_63, flow * 0.6, b0),
            ("right_middle_bristle", -1.134_464, flow * 1.2, b1),
            ("right_bottom_bristle", -1.221_730_5, flow * 1.3, b2),
            ("left_top_bristle", 0.872_664_63, flow * 0.6, b0),
            ("left_middle_bristle", 1.134_464, flow * 1.2, b1),
            ("left_bottom_bristle", 1.221_730_5, flow * 1.3, b2),
        ] {
            let v = &mut p.get(name)[5];
            *v = base;
            *v += df;
            *v += db;
        }
    } else {
        for (name, df, db) in [
            ("bristle2", flow * 0.6, b0),
            ("bristle1", flow * 1.2, b1),
            ("bristle0", flow * 1.3, b2),
        ] {
            let v = &mut p.get(name)[3];
            *v += df;
            *v += db;
        }
    }
}

// ---- snow golem -----------------------------------------------------------
/// `SnowGolemModel.setupAnim`.
pub fn snow_golem(p: &mut Poses, s: &State) {
    let to_rad = rad(PI / 180.0);
    let y_rad = s.y_rot * to_rad;
    {
        let h = p.get("head");
        h[4] = y_rad;
        h[3] = s.x_rot * to_rad;
    }
    let y = y_rad * 0.25;
    p.yrot("upper_body", y);
    let (sin, cos) = (y.msin(), y.mcos());
    {
        let l = p.get("left_arm");
        l[4] = y;
        l[0] = cos * 5.0;
        l[2] = -sin * 5.0;
    }
    let r = p.get("right_arm");
    r[4] = y + FPI;
    r[0] = -cos * 5.0;
    r[2] = sin * 5.0;
}

// ---- silverfish and endermite ---------------------------------------------
const SEGMENTS: [&str; 7] = [
    "segment0", "segment1", "segment2", "segment3", "segment4", "segment5", "segment6",
];
/// `SilverfishModel.setupAnim`.
pub fn silverfish(p: &mut Poses, s: &State) {
    let mut ys = [0.0f32; 7];
    let mut xs = [0.0f32; 7];
    for i in 0..7usize {
        let d = (i as i32 - 2).abs();
        let phase = s.age * 0.9 + i as f32 * 0.15 * FPI;
        ys[i] = phase.mcos() * FPI * 0.05 * (1 + d) as f32;
        xs[i] = phase.msin() * FPI * 0.2 * d as f32;
        let seg = p.get(SEGMENTS[i]);
        seg[4] = ys[i];
        seg[0] = xs[i];
    }
    p.yrot("layer0", ys[2]);
    {
        let l1 = p.get("layer1");
        l1[4] = ys[4];
        l1[0] = xs[4];
    }
    let l2 = p.get("layer2");
    l2[4] = ys[1];
    l2[0] = xs[1];
}
/// `EndermiteModel.setupAnim`.
pub fn endermite(p: &mut Poses, s: &State) {
    for i in 0..4usize {
        let d = (i as i32 - 2).abs();
        let phase = s.age * 0.9 + i as f32 * 0.15 * FPI;
        let seg = p.get(SEGMENTS[i]);
        seg[4] = phase.mcos() * FPI * 0.01 * (1 + d) as f32;
        seg[0] = phase.msin() * FPI * 0.1 * d as f32;
    }
}

// ---- parrot ---------------------------------------------------------------
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ParrotPose {
    #[default]
    Standing,
    Flying,
    OnShoulder,
    Sitting,
    Party,
}
/// `ParrotModel.setupAnim`.
pub fn parrot(p: &mut Poses, s: &State, pose: ParrotPose, flap_angle: f32) {
    use ParrotPose as P;
    match pose {
        P::Flying => {
            adds(p, "left_leg", 3, rad(PI * 2.0 / 9.0));
            adds(p, "right_leg", 3, rad(PI * 2.0 / 9.0));
        }
        P::Sitting => {
            adds(p, "head", 1, 1.9);
            {
                let t = p.get("tail");
                t[3] += rad(PI / 6.0);
                t[1] += 1.9;
            }
            adds(p, "body", 1, 1.9);
            {
                let lw = p.get("left_wing");
                lw[5] = -0.0873;
                lw[1] += 1.9;
            }
            {
                let rw = p.get("right_wing");
                rw[5] = 0.0873;
                rw[1] += 1.9;
            }
            for leg in ["left_leg", "right_leg"] {
                let l = p.get(leg);
                l[1] += 1.9;
                l[3] += rad(PI / 2.0);
            }
        }
        P::Party => {
            p.zrot("left_leg", rad(-PI / 9.0));
            p.zrot("right_leg", rad(PI / 9.0));
        }
        _ => {}
    }
    head_look(p, s);
    let flutter = |p: &mut Poses, cos_walk: f32| {
        let bob = flap_angle * 0.3;
        adds(p, "head", 1, bob);
        {
            let t = p.get("tail");
            t[3] += cos_walk * 0.3 * s.speed;
            t[1] += bob;
        }
        adds(p, "body", 1, bob);
        {
            let lw = p.get("left_wing");
            lw[5] = -0.0873 - flap_angle;
            lw[1] += bob;
        }
        {
            let rw = p.get("right_wing");
            rw[5] = 0.0873 + flap_angle;
            rw[1] += bob;
        }
        adds(p, "left_leg", 1, bob);
        adds(p, "right_leg", 1, bob);
    };
    match pose {
        P::Standing => {
            let cos_walk = (s.pos * 0.6662).mcos();
            let bob = flap_angle * 0.3;
            {
                let ll = p.get("left_leg");
                ll[3] += cos_walk * 1.4 * s.speed;
                ll[1] += bob;
            }
            {
                let rl = p.get("right_leg");
                rl[3] += (s.pos * 0.6662 + FPI).mcos() * 1.4 * s.speed;
                rl[1] += bob;
            }
            adds(p, "head", 1, bob);
            {
                let t = p.get("tail");
                t[3] += cos_walk * 0.3 * s.speed;
                t[1] += bob;
            }
            adds(p, "body", 1, bob);
            {
                let lw = p.get("left_wing");
                lw[5] = -0.0873 - flap_angle;
                lw[1] += bob;
            }
            let rw = p.get("right_wing");
            rw[5] = 0.0873 + flap_angle;
            rw[1] += bob;
        }
        P::Flying | P::OnShoulder => flutter(p, (s.pos * 0.6662).mcos()),
        P::Sitting => {}
        P::Party => {
            let (x, y) = (s.age.mcos(), s.age.msin());
            {
                let h = p.get("head");
                h[0] += x;
                h[1] += y;
                h[3] = 0.0;
                h[4] = 0.0;
                h[5] = y * 0.4;
            }
            {
                let b = p.get("body");
                b[0] += x;
                b[1] += y;
            }
            {
                let lw = p.get("left_wing");
                lw[5] = -0.0873 - flap_angle;
                lw[0] += x;
                lw[1] += y;
            }
            {
                let rw = p.get("right_wing");
                rw[5] = 0.0873 + flap_angle;
                rw[0] += x;
                rw[1] += y;
            }
            let t = p.get("tail");
            t[0] += x;
            t[1] += y;
        }
    }
}

// ---- bee ------------------------------------------------------------------
#[derive(Clone, Copy, Debug)]
pub struct Bee {
    pub has_stinger: bool,
    pub on_ground: bool,
    pub angry: bool,
    pub roll_amount: f32,
}
/// `BeeModel` / `AdultBeeModel.setupAnim`.
pub fn bee(p: &mut Poses, s: &State, b: &Bee) {
    p.visible("stinger", b.has_stinger);
    let age = s.age;
    if !b.on_ground {
        let speed = age * 120.32113 * rad(PI / 180.0);
        let (x, y, z) = {
            let r = p.get("right_wing");
            r[4] = 0.0;
            r[5] = speed.mcos() * FPI * 0.15;
            (r[3], r[4], r[5])
        };
        {
            let l = p.get("left_wing");
            l[3] = x;
            l[4] = y;
            l[5] = -z;
        }
        p.xrot("middle_legs", rad(PI / 4.0));
        if !b.angry {
            let bob = (age * 0.18).mcos();
            {
                let bone = p.get("bone");
                bone[3] = 0.1 + bob * FPI * 0.025;
                bone[1] += -(bob * 0.9);
            }
            p.xrot("front_legs", -bob * FPI * 0.1 + rad(PI / 8.0));
            p.xrot("back_legs", -bob * FPI * 0.05 + rad(PI / 4.0));
            if !s.baby {
                let ant = bob * FPI * 0.03;
                p.xrot("left_antenna", ant);
                p.xrot("right_antenna", ant);
            }
        } else {
            p.xrot("front_legs", rad(PI / 4.0));
            p.xrot("back_legs", rad(PI / 4.0));
        }
    }
    if b.roll_amount > 0.0 {
        let bone = p.get("bone");
        bone[3] = rot_lerp_rad(b.roll_amount, bone[3], 3.091_592_8);
    }
}

// ---- bat ------------------------------------------------------------------
/// `BatModel.setupAnim`.
pub fn bat(
    p: &mut Poses,
    s: &State,
    resting: bool,
    fly: &AnimationState,
    rest: &AnimationState,
    a: &Animations,
) {
    if resting {
        p.yrot("head", s.y_rot * rad(PI / 180.0));
    }
    run(a, "BatAnimation.BAT_FLYING", fly, s, p);
    run(a, "BatAnimation.BAT_RESTING", rest, s, p);
}

// ---- armadillo ------------------------------------------------------------
#[derive(Clone, Debug, Default)]
pub struct Armadillo {
    pub hiding_in_shell: bool,
    pub roll_out: AnimationState,
    pub roll_up: AnimationState,
    pub peek: AnimationState,
}
/// `ArmadilloModel.setupAnim`.
pub fn armadillo(p: &mut Poses, s: &State, st: &Armadillo, a: &Animations) {
    let (walk_name, roll_out, roll_up, peek) = if s.baby {
        (
            "BabyArmadilloAnimation.ARMADILLO_BABY_WALK",
            "BabyArmadilloAnimation.ARMADILLO_BABY_ROLL_OUT",
            "BabyArmadilloAnimation.ARMADILLO_BABY_ROLL_UP",
            "BabyArmadilloAnimation.ARMADILLO_BABY_PEEK",
        )
    } else {
        (
            "ArmadilloAnimation.ARMADILLO_WALK",
            "ArmadilloAnimation.ARMADILLO_ROLL_OUT",
            "ArmadilloAnimation.ARMADILLO_ROLL_UP",
            "ArmadilloAnimation.ARMADILLO_PEEK",
        )
    };
    if st.hiding_in_shell {
        p.skip_draw("body");
        p.visible("left_hind_leg", false);
        p.visible("right_hind_leg", false);
        p.visible("tail", false);
    } else {
        p.visible("cube", false);
        let to_rad = rad(PI / 180.0);
        let h = p.get("head");
        h[3] = s.x_rot.clamp(-22.5, 25.0) * to_rad;
        h[4] = s.y_rot.clamp(-32.5, 32.5) * to_rad;
        walk(a, walk_name, s, 16.5, 2.5, p);
    }
    run(a, roll_out, &st.roll_out, s, p);
    run(a, roll_up, &st.roll_up, s, p);
    run(a, peek, &st.peek, s, p);
}

// ---- axolotl --------------------------------------------------------------
#[derive(Clone, Debug, Default)]
pub struct Axolotl {
    pub playing_dead: f32,
    pub in_water: f32,
    pub on_ground: f32,
    pub moving: f32,
    pub swim: AnimationState,
    pub walk: AnimationState,
    pub idle_on_ground: AnimationState,
    pub idle_underwater_on_ground: AnimationState,
    pub idle_underwater: AnimationState,
    pub play_dead: AnimationState,
}
/// `AdultAxolotlModel` / `BabyAxolotlModel.setupAnim`.
pub fn axolotl(p: &mut Poses, s: &State, x: &Axolotl, a: &Animations) {
    if s.baby {
        if x.walk.started.is_some() {
            walk(
                a,
                "BabyAxolotlAnimation.AXOLOTL_WALK_FLOOR",
                s,
                15.0,
                30.0,
                p,
            );
        }
        run(a, "BabyAxolotlAnimation.BABY_AXOLOTL_SWIM", &x.swim, s, p);
        run(
            a,
            "BabyAxolotlAnimation.WALK_FLOOR_UNDERWATER",
            // The model reads `walkAnimationState` again here, not the
            // underwater state the renderer also copies.
            &x.walk,
            s,
            p,
        );
        run(
            a,
            "BabyAxolotlAnimation.BABY_AXOLOTL_IDLE_FLOOR",
            &x.idle_on_ground,
            s,
            p,
        );
        run(
            a,
            "BabyAxolotlAnimation.IDLE_UNDERWATER",
            &x.idle_underwater,
            s,
            p,
        );
        run(
            a,
            "BabyAxolotlAnimation.IDLE_FLOOR_UNDERWATER",
            &x.idle_underwater_on_ground,
            s,
            p,
        );
        run(
            a,
            "BabyAxolotlAnimation.BABY_AXOLOTL_PLAY_DEAD",
            &x.play_dead,
            s,
            p,
        );
        return;
    }
    let not_moving = 1.0 - x.moving;
    let mirrored = 1.0 - x.on_ground.min(x.moving);
    adds(p, "body", 4, s.y_rot * rad(PI / 180.0));
    axolotl_swim(p, s.age, s.x_rot, x.moving.min(x.in_water));
    axolotl_hover(p, s.age, not_moving.min(x.in_water));
    axolotl_crawl(p, s.age, x.moving.min(x.on_ground));
    axolotl_lay(p, s.age, not_moving.min(x.on_ground));
    axolotl_dead(p, x.playing_dead);
    if mirrored > 1.0e-5 {
        let l_hind = {
            let l = p.get("left_hind_leg");
            [l[3], l[4], l[5]]
        };
        let l_front = {
            let l = p.get("left_front_leg");
            [l[3], l[4], l[5]]
        };
        for (part, l) in [("right_hind_leg", l_hind), ("right_front_leg", l_front)] {
            let r = p.get(part);
            r[3] += l[0] * mirrored;
            r[4] += -l[1] * mirrored;
            r[5] += -l[2] * mirrored;
        }
    }
}
fn axolotl_lay(p: &mut Poses, age: f32, factor: f32) {
    if factor <= 1.0e-5 {
        return;
    }
    let sway = age * 0.09;
    let sine = sway.msin();
    let cosine = sway.mcos();
    let movement = sine * sine - 2.0 * sine;
    let movement2 = cosine * cosine - 3.0 * sine;
    {
        let h = p.get("head");
        h[3] += -0.09 * movement * factor;
        h[5] += -0.2 * factor;
    }
    adds(p, "tail", 4, (-0.1 + 0.1 * movement) * factor);
    let gill = (0.6 + 0.05 * movement2) * factor;
    adds(p, "top_gills", 3, gill);
    adds(p, "left_gills", 4, -gill);
    adds(p, "right_gills", 4, gill);
    {
        let lh = p.get("left_hind_leg");
        lh[3] += 1.1 * factor;
        lh[4] += 1.0 * factor;
    }
    let lf = p.get("left_front_leg");
    lf[3] += 0.8 * factor;
    lf[4] += 2.3 * factor;
    lf[5] += -0.5 * factor;
}
fn axolotl_crawl(p: &mut Poses, age: f32, factor: f32) {
    if factor <= 1.0e-5 {
        return;
    }
    let sway = age * 0.11;
    let cosine = sway.mcos();
    let hind_y = (cosine * cosine - 2.0 * cosine) / 5.0;
    let front_y = 0.7 * cosine;
    let head_tail = 0.09 * cosine * factor;
    adds(p, "head", 4, head_tail);
    adds(p, "tail", 4, head_tail);
    let gill = (0.6 - 0.08 * (cosine * cosine + 2.0 * sway.msin())) * factor;
    adds(p, "top_gills", 3, gill);
    adds(p, "left_gills", 4, -gill);
    adds(p, "right_gills", 4, gill);
    let hind_x = 0.942_477_9 * factor;
    let front_x = 1.099_557_4 * factor;
    {
        let lh = p.get("left_hind_leg");
        lh[3] += hind_x;
        lh[4] += (1.5 - hind_y) * factor;
        lh[5] += -0.1 * factor;
    }
    {
        let lf = p.get("left_front_leg");
        lf[3] += front_x;
        lf[4] += (rad(PI / 2.0) - front_y) * factor;
    }
    {
        let rh = p.get("right_hind_leg");
        rh[3] += hind_x;
        rh[4] += (-1.0 - hind_y) * factor;
    }
    let rf = p.get("right_front_leg");
    rf[3] += front_x;
    rf[4] += (rad(-PI / 2.0) - front_y) * factor;
}
fn axolotl_hover(p: &mut Poses, age: f32, factor: f32) {
    if factor <= 1.0e-5 {
        return;
    }
    let sway = age * 0.075;
    let cosine = sway.mcos();
    let sine = sway.msin() * 0.15;
    let body_x = (-0.15 + 0.075 * cosine) * factor;
    {
        let b = p.get("body");
        b[3] += body_x;
        b[1] += -(sine * factor);
    }
    adds(p, "head", 3, -body_x);
    adds(p, "top_gills", 3, 0.2 * cosine * factor);
    let gill_y = (-0.3 * cosine - 0.19) * factor;
    adds(p, "left_gills", 4, gill_y);
    adds(p, "right_gills", 4, -gill_y);
    {
        let lh = p.get("left_hind_leg");
        lh[3] += (rad(PI * 3.0 / 4.0) - cosine * 0.11) * factor;
        lh[4] += 0.471_238_94 * factor;
        lh[5] += 1.727_876_1 * factor;
    }
    {
        let lf = p.get("left_front_leg");
        lf[3] += (rad(PI / 4.0) - cosine * 0.2) * factor;
        lf[4] += 2.042_035 * factor;
    }
    adds(p, "tail", 4, 0.5 * cosine * factor);
}
fn axolotl_swim(p: &mut Poses, age: f32, x_rot: f32, factor: f32) {
    if factor <= 1.0e-5 {
        return;
    }
    let sway = age * 0.33;
    let sine = sway.msin();
    let cosine = sway.mcos();
    let body_sway = 0.13 * sine;
    {
        let b = p.get("body");
        b[3] += (x_rot * rad(PI / 180.0) + body_sway) * factor;
        b[1] += -(0.45 * cosine * factor);
    }
    adds(p, "head", 3, -(body_sway * 1.8 * factor));
    adds(p, "top_gills", 3, (-0.5 * sine - 0.8) * factor);
    let gill_y = (0.3 * sine + 0.9) * factor;
    adds(p, "left_gills", 4, gill_y);
    adds(p, "right_gills", 4, -gill_y);
    adds(p, "tail", 4, 0.3 * (sway * 0.9).mcos() * factor);
    let leg_z = rad(PI / 2.0) * factor;
    {
        let lh = p.get("left_hind_leg");
        lh[3] += 1.884_955_8 * factor;
        lh[4] += -0.4 * sine * factor;
        lh[5] += leg_z;
    }
    let lf = p.get("left_front_leg");
    lf[3] += 1.884_955_8 * factor;
    lf[4] += (-0.2 * cosine - 0.1) * factor;
    lf[5] += leg_z;
}
fn axolotl_dead(p: &mut Poses, factor: f32) {
    if factor <= 1.0e-5 {
        return;
    }
    {
        let lh = p.get("left_hind_leg");
        lh[3] += 1.413_716_7 * factor;
        lh[4] += 1.099_557_4 * factor;
        lh[5] += rad(PI / 4.0) * factor;
    }
    {
        let lf = p.get("left_front_leg");
        lf[3] += rad(PI / 4.0) * factor;
        lf[4] += 2.042_035 * factor;
    }
    let b = p.get("body");
    b[3] += -0.15 * factor;
    b[5] += 0.35 * factor;
}

// ---- frog -----------------------------------------------------------------
#[derive(Clone, Debug, Default)]
pub struct Frog {
    pub swimming: bool,
    pub jump: AnimationState,
    pub croak: AnimationState,
    pub tongue: AnimationState,
    pub swim_idle: AnimationState,
}
/// `FrogModel.setupAnim`.
pub fn frog(p: &mut Poses, s: &State, f: &Frog, a: &Animations) {
    run(a, "FrogAnimation.FROG_JUMP", &f.jump, s, p);
    run(a, "FrogAnimation.FROG_CROAK", &f.croak, s, p);
    run(a, "FrogAnimation.FROG_TONGUE", &f.tongue, s, p);
    if f.swimming {
        walk(a, "FrogAnimation.FROG_SWIM", s, 1.0, 2.5, p);
    } else {
        walk(a, "FrogAnimation.FROG_WALK", s, 1.5, 2.5, p);
    }
    run(a, "FrogAnimation.FROG_IDLE_WATER", &f.swim_idle, s, p);
    p.visible("croaking_body", f.croak.started.is_some());
}

// ---- rabbit ---------------------------------------------------------------
/// `RabbitModel.setupAnim`.
pub fn rabbit(
    p: &mut Poses,
    s: &State,
    hop: &AnimationState,
    tilt: &AnimationState,
    a: &Animations,
) {
    if tilt.started.is_none() {
        let to_rad = rad(PI / 180.0);
        let h = p.get("head");
        h[4] = s.y_rot * to_rad;
        h[3] = s.x_rot * to_rad;
    }
    let (hop_name, tilt_name) = if s.baby {
        (
            "BabyRabbitAnimation.HOP",
            "BabyRabbitAnimation.IDLE_HEAD_TILT",
        )
    } else {
        ("RabbitAnimation.HOP", "RabbitAnimation.IDLE_HEAD_TILT")
    };
    run(a, hop_name, hop, s, p);
    run(a, tilt_name, tilt, s, p);
}

// ---- fox ------------------------------------------------------------------
#[derive(Clone, Copy, Debug, Default)]
pub struct Fox {
    pub crouching: bool,
    pub sleeping: bool,
    pub sitting: bool,
    pub pouncing: bool,
    pub faceplanted: bool,
    pub head_roll_angle: f32,
    pub crouch_amount: f32,
    /// `FoxModel.legMotionPos` after this frame's `+= 0.67`.
    pub leg_motion_pos: f32,
}
/// `FoxModel` / `AdultFoxModel` / `BabyFoxModel.setupAnim`.
pub fn fox(p: &mut Poses, s: &State, f: &Fox, a: &Animations) {
    let baby = s.baby;
    let age_scale = if baby { 0.5 } else { 1.0 };
    // setWalkingPose
    p.zrot("head", f.head_roll_angle);
    if baby {
        walk(a, "FoxBabyAnimation.FOX_BABY_WALK", s, 1.0, 2.5, p);
    } else {
        let (pos, speed) = (s.pos, s.speed);
        let a = (pos * 0.6662).mcos() * 1.4 * speed;
        let b = (pos * 0.6662 + FPI).mcos() * 1.4 * speed;
        p.xrot("right_hind_leg", a);
        p.xrot("left_hind_leg", b);
        p.xrot("right_front_leg", b);
        p.xrot("left_front_leg", a);
    }
    if f.crouching {
        // setCrouchingPose
        let wiggle = s.age.mcos() * 0.05;
        {
            let b = p.get("body");
            b[3] += 0.104_719_76;
            b[4] = wiggle;
            b[1] += if baby {
                f.crouch_amount / 6.0
            } else {
                f.crouch_amount
            };
        }
        adds(p, "head", 1, f.crouch_amount * age_scale);
        p.zrot("right_hind_leg", wiggle);
        p.zrot("left_hind_leg", wiggle);
        p.zrot("right_front_leg", wiggle / 2.0);
        p.zrot("left_front_leg", wiggle / 2.0);
    } else if f.sleeping {
        // setSleepingPose
        for leg in [
            "right_hind_leg",
            "left_hind_leg",
            "right_front_leg",
            "left_front_leg",
        ] {
            p.visible(leg, false);
        }
        if baby {
            {
                let b = p.get("body");
                b[5] = rad(-PI / 2.0);
                b[3] = rad(-PI / 18.0);
                b[1] += 1.5;
                b[2] += -1.5;
                b[0] += -1.5;
            }
            {
                let t = p.get("tail");
                t[3] = -2.181_661_6;
                t[0] += -0.7;
                t[2] += 0.6;
                t[1] += 0.9;
            }
            let h = p.get("head");
            h[0] += -2.0;
            h[1] += 2.8;
            h[2] += -4.0;
            h[4] = rad(-PI * 2.0 / 3.0);
            h[5] = 0.0;
        } else {
            {
                let b = p.get("body");
                b[5] = rad(-PI / 2.0);
                b[1] += 5.0;
            }
            p.xrot("tail", rad(-PI * 5.0 / 6.0));
            let h = p.get("head");
            h[0] += 2.0;
            h[1] += 2.99;
            h[4] = rad(-PI * 2.0 / 3.0);
            h[5] = 0.0;
        }
    } else if f.sitting {
        // setSittingPose
        if baby {
            {
                let h = p.get("head");
                h[3] = 0.0;
                h[4] = 0.0;
                h[1] += -0.75;
                h[2] += 0.0;
            }
            {
                let b = p.get("body");
                b[3] = -0.959_931;
                b[2] += -(4.5 * age_scale);
                b[1] += 3.0 * age_scale;
            }
            {
                let t = p.get("tail");
                t[1] += -0.6;
                t[2] += -(2.0 * age_scale);
                t[3] = 0.959_931_14;
            }
            {
                let rf = p.get("right_front_leg");
                rf[3] = rad(-PI / 12.0);
                rf[2] += -1.5;
                rf[0] += 0.01;
            }
            {
                let lf = p.get("left_front_leg");
                lf[3] = rad(-PI / 12.0);
                lf[2] += -1.5;
                lf[0] += -0.01;
            }
            {
                let rh = p.get("right_hind_leg");
                rh[2] += -3.75;
                rh[0] += 0.01;
            }
            let lh = p.get("left_hind_leg");
            lh[2] += -3.75;
            lh[0] += -0.01;
        } else {
            {
                let h = p.get("head");
                h[3] = 0.0;
                h[4] = 0.0;
                h[1] += -6.5;
                h[2] += 2.75;
            }
            {
                let b = p.get("body");
                b[3] = rad(PI / 6.0);
                b[1] += -7.0;
                b[2] += 3.0;
            }
            {
                let t = p.get("tail");
                t[3] = rad(PI / 4.0);
                t[2] += -1.0;
            }
            p.xrot("right_front_leg", rad(-PI / 12.0));
            p.xrot("left_front_leg", rad(-PI / 12.0));
            {
                let rh = p.get("right_hind_leg");
                rh[3] = rad(-PI * 5.0 / 12.0);
                rh[1] += 4.0;
                rh[2] += -0.25;
            }
            let lh = p.get("left_hind_leg");
            lh[3] = rad(-PI * 5.0 / 12.0);
            lh[1] += 4.0;
            lh[2] += -0.25;
        }
    }
    if f.pouncing && !baby {
        let crouch = f.crouch_amount / 2.0;
        adds(p, "body", 1, -crouch);
        adds(p, "head", 1, -crouch);
    }
    if f.sleeping {
        let h = p.get("head");
        h[3] = 0.0;
        h[4] = rad(-PI * 2.0 / 3.0);
        h[5] = (s.age * 0.027).mcos() / 22.0;
    } else if !f.faceplanted && !f.crouching {
        let to_rad = rad(PI / 180.0);
        let h = p.get("head");
        h[3] = s.x_rot * to_rad;
        h[4] = s.y_rot * to_rad;
    }
    if f.faceplanted {
        let m = f.leg_motion_pos;
        let a = (m * 0.4662).mcos() * 0.1;
        let b = (m * 0.4662 + FPI).mcos() * 0.1;
        p.xrot("right_hind_leg", a);
        p.xrot("left_hind_leg", b);
        p.xrot("right_front_leg", b);
        p.xrot("left_front_leg", a);
    }
}

// ---- adapters ---------------------------------------------------------------
/// Dispatch for the species ported here; `false` when `m` is not one of them.
pub fn anim(m: &Mob, s: &State, p: &mut Poses, a: &Animations) -> bool {
    let st = &m.anim.states;
    match m.species() {
        Species::Goat => goat(p, s, &Goat::from_mob(m)),
        Species::PolarBear => polar_bear(p, s, super::polar_bear::standing_scale(m, s.partial)),
        Species::Panda => panda(p, s, &super::panda::pose(m, s.partial)),
        Species::Llama | Species::TraderLlama => {
            llama(p, s, m.extra.chested && !s.baby);
        }
        Species::Turtle => turtle(
            p,
            s,
            &Turtle {
                on_land: !m.fluids.in_water && m.on_ground,
                laying_egg: m.extra.flag2,
                has_egg: m.extra.flag,
            },
        ),
        Species::Strider => strider(p, s, m.rider.is_some()),
        Species::SnowGolem => snow_golem(p, s),
        Species::Silverfish => silverfish(p, s),
        Species::Endermite => endermite(p, s),
        Species::Parrot => {
            let flap = m.anim.flap_o + (m.anim.flap - m.anim.flap_o) * s.partial;
            let speed = m.anim.flap_speed_o + (m.anim.flap_speed - m.anim.flap_speed_o) * s.partial;
            // `Parrot.isFlying` is `!onGround`, in water too.
            let pose = if m.extra.party_jukebox.is_some() {
                ParrotPose::Party
            } else if m.extra.sitting {
                ParrotPose::Sitting
            } else if !m.on_ground {
                ParrotPose::Flying
            } else {
                ParrotPose::Standing
            };
            parrot(p, s, pose, (flap.msin() + 1.0) * speed);
        }
        Species::Bee => bee(
            p,
            s,
            &Bee {
                has_stinger: !super::bee::has_stung(m),
                on_ground: m.on_ground && m.velocity.length_squared() < 1.0e-7,
                // The anger end time is cleared the tick after it passes.
                angry: super::bee::get(m).is_some_and(|b| b.anger_end > 0),
                // Bee.getRollAmount(partialTick).
                roll_amount: super::bee::get(m)
                    .map_or(0.0, |b| b.roll_o + (b.roll - b.roll_o) * s.partial),
            },
        ),
        Species::Bat => bat(p, s, m.extra.flag, &st[0], &st[1], a),
        Species::Armadillo => armadillo(
            p,
            s,
            &Armadillo {
                hiding_in_shell: super::armadillo::hiding_in_shell(m),
                roll_out: st[0],
                roll_up: st[1],
                peek: st[2],
            },
            a,
        ),
        Species::Axolotl => axolotl(p, s, &Axolotl::from_mob(m, s.partial), a),
        Species::Frog => frog(
            p,
            s,
            &Frog {
                swimming: m.fluids.in_water,
                jump: st[0],
                croak: st[1],
                tongue: st[2],
                swim_idle: st[3],
            },
            a,
        ),
        Species::Rabbit => rabbit(p, s, &st[0], &st[1], a),
        Species::Fox => fox(p, s, &super::fox::pose(m, s.partial), a),
        _ => return false,
    }
    true
}
impl Axolotl {
    pub fn from_mob(m: &Mob, partial: f32) -> Self {
        let x = &m.extra.axolotl;
        Self {
            playing_dead: x.factor(0, partial),
            in_water: x.factor(1, partial),
            on_ground: x.factor(2, partial),
            moving: x.factor(3, partial),
            // Native baby model deliberately reads walkAnimationState, not its underwater counterpart.
            walk: x.states[0],
            swim: x.states[1],
            idle_on_ground: x.states[3],
            idle_underwater: x.states[4],
            idle_underwater_on_ground: x.states[5],
            play_dead: x.states[6],
        }
    }
}
