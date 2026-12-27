//! Things that blend: everything a frame is made of can be added, scaled and mixed field by field.
use glam::{Vec2, Vec3, Vec4};

pub trait Linear: Copy {
    fn zero() -> Self;
    fn plus(self, o: Self) -> Self;
    fn times(self, k: f32) -> Self;
    /// `self` at 0, `o` at 1. Beyond 0..1 it overshoots, which is often wanted.
    fn mix(self, o: Self, t: f32) -> Self {
        self.times(1.0 - t).plus(o.times(t))
    }
}

macro_rules! plain {
    ($($t:ty = $z:expr),*) => { $(impl Linear for $t {
        fn zero() -> Self { $z }
        fn plus(self, o: Self) -> Self { self + o }
        fn times(self, k: f32) -> Self { self * k }
    })* };
}
plain!(f32 = 0.0, Vec2 = Vec2::ZERO, Vec3 = Vec3::ZERO, Vec4 = Vec4::ZERO);

impl<T: Linear, const N: usize> Linear for [T; N] {
    fn zero() -> Self {
        [T::zero(); N]
    }
    fn plus(self, o: Self) -> Self {
        std::array::from_fn(|i| self[i].plus(o[i]))
    }
    fn times(self, k: f32) -> Self {
        self.map(|x| x.times(k))
    }
}

/// A struct whose every field blends, with `+`, `-`, `* f32`, `mix` and an all-zero `ZERO`-like `Default` unless the
/// struct says otherwise.
#[macro_export]
macro_rules! linear {
    ($(#[$m:meta])* pub struct $n:ident { $($(#[$fm:meta])* pub $f:ident : $t:ty),* $(,)? }) => {
        $(#[$m])* #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct $n { $($(#[$fm])* pub $f: $t),* }
        impl $crate::linear::Linear for $n {
            fn zero() -> Self { Self { $($f: <$t as $crate::linear::Linear>::zero()),* } }
            fn plus(self, o: Self) -> Self { Self { $($f: $crate::linear::Linear::plus(self.$f, o.$f)),* } }
            fn times(self, k: f32) -> Self { Self { $($f: $crate::linear::Linear::times(self.$f, k)),* } }
        }
        impl std::ops::Add for $n { type Output = Self; fn add(self, o: Self) -> Self { $crate::linear::Linear::plus(self, o) } }
        impl std::ops::AddAssign for $n { fn add_assign(&mut self, o: Self) { *self = *self + o; } }
        impl std::ops::Sub for $n { type Output = Self; fn sub(self, o: Self) -> Self { self + $crate::linear::Linear::times(o, -1.0) } }
        impl std::ops::Mul<f32> for $n { type Output = Self; fn mul(self, k: f32) -> Self { $crate::linear::Linear::times(self, k) } }
        impl $n {
            pub fn mix(self, o: Self, t: f32) -> Self { $crate::linear::Linear::mix(self, o, t) }
        }
    };
}
