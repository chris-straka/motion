//! motionforge core: deterministic animation math (MIT).
//!
//! Clip I/O, retarget transfer, stylizer, physics pass, AutoPose
//! inference, GLB rig adapters (standardize, animate, pose test), the clip
//! library and foot-plant markers. Zero dependencies; byte-deterministic outputs.

pub mod animate;
pub mod attack;
pub mod autopose;
pub mod clean;
pub mod clip;
pub mod cliplib;
pub mod contact;
pub mod creature;
pub mod detmath;
pub mod fixture;
pub mod footpin;
pub mod giant;
pub mod glb;
pub mod hand_frames;
pub mod helpers;
pub mod humanoid;
pub mod json;
pub mod keypose;
pub mod limits;
pub mod markers;
pub mod math;
pub mod motioncheck;
pub mod physics;
pub mod posetest;
pub mod readcam;
pub mod retarget;
pub mod rig;
pub mod sha256;
pub mod standardize;
pub mod stylize;
pub mod stylize_body;
pub mod width_refit;
