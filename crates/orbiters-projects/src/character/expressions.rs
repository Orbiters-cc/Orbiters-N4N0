//! Match whole shape names. A saved descriptor takes precedence over a
//! phoneme inferred from a name. Return the stage name for the selected channel.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Binding {
    Face(&'static str),
    Viseme(usize),
    Other,
}

pub(super) fn binding(name: &str) -> Binding {
    use Binding::*;
    let key: String = name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    let mut k = key.as_str();
    for prefix in ["vrcv", "visemelt", "viseme", "aav"] {
        if let Some(phone) = k.strip_prefix(prefix) {
            if let Some(i) = ["sil", "pp", "ff", "th", "dd", "kk", "ch", "ss", "nn", "rr", "aa", "e", "ih", "oh", "ou"].iter().position(|&n| n == phone) {
                return Viseme(i);
            }
        }
    }
    for prefix in ["arkit", "unifiedexpressions", "sranipal", "vrcft", "facetracking"] {
        if let Some(t) = k.strip_prefix(prefix) {
            k = t;
            break;
        }
    }
    let canonical = match k {
        "あ" => return Viseme(10),
        "い" => return Viseme(12),
        "う" => return Viseme(14),
        "え" => return Viseme(11),
        "お" => return Viseme(13),
        "blink" | "vrcblink" | "eyesclosed" | "eyeclose" | "eyesclose" | "closeeyes" | "fcleyeclose" | "まばたき" | "瞬き" => "Blink",
        "blinkl" | "blinkleft" | "winkleft" | "winkl" | "vrcblinkleft" | "fcleyeclosel" | "eyeclosel" | "eyeclosedleft" | "eyeblinkleft" | "eyeblinkl"
        | "eyeclosedl" | "eyeleftblink" | "leftblink" | "eyeleftclosed" | "ウィンク" | "ウィンク２" => "Blink_L",
        "blinkr" | "blinkright" | "winkright" | "winkr" | "vrcblinkright" | "fcleyecloser" | "eyecloser" | "eyeclosedright" | "eyeblinkright" | "eyeblinkr"
        | "eyeclosedr" | "eyerightblink" | "rightblink" | "eyerightclosed" | "ウィンク右" | "ウィンク２右" => "Blink_R",
        "eyeswide" | "eyewide" | "fcleyesurprised" | "びっくり" | "surprisedeyes" => "EyesWide",
        "eyewidel" | "eyeswidel" | "eyewideleft" | "eyeleftwide" => "EyeWide_L",
        "eyewider" | "eyeswider" | "eyewideright" | "eyerightwide" => "EyeWide_R",
        "eyesqueezeboth" | "eyesquint" | "squint" | "smileeyes" | "笑い" => "Eye_Squeeze_Both",
        "lidlowl" | "eyesquintleft" | "eyesquintl" | "eyeleftsqueeze" | "eyesqueezeleft" => "LidLow_L",
        "lidlowr" | "eyesquintright" | "eyesquintr" | "eyerightsqueeze" | "eyesqueezeright" => "LidLow_R",
        "eyeangryboth" | "angryeyes" | "browfrown" | "angry" | "fclbrwangry" | "怒り" => "Eye_Angry_Both",
        "sad" | "sadeyes" | "fclbrwsorrow" | "困る" | "悲しい" => "Sad",
        "browupl" | "browupleft" | "browouterupleft" | "browouterupl" | "eyebrowraiseleft" | "browleftup" => "BrowUp_L",
        "browupr" | "browupright" | "browouterupright" | "browouterupr" | "eyebrowraiseright" | "browrightup" => "BrowUp_R",
        "browdownl" | "browdownleft" | "browlowererleft" | "browleftdown" => "BrowDown_L",
        "browdownr" | "browdownright" | "browlowererright" | "browrightdown" => "BrowDown_R",
        "pupilsbigl" | "eyedilationleft" | "pupildilateleft" | "pupilbiggeranim" | "pupilsbig" => "PupilsBig_L",
        "pupilsbigr" | "eyedilationright" | "pupildilateright" => "PupilsBig_R",
        "pupilssmalll" | "eyeconstrictleft" | "pupilconstrictleft" | "pupilsmalleranim" | "pupilssmall" | "瞳小" => "PupilsSmall_L",
        "pupilssmallr" | "eyeconstrictright" | "pupilconstrictright" => "PupilsSmall_R",
        "smile" | "mouthsmile" | "mouthsmile1" | "chillsmile" | "neutralsmile" | "happy" | "fclmthfun" | "にっこり" | "にやり" => "Smile",
        "smilel" | "mouthsmileleft" | "mouthsmilel" | "mouthleftsmile" | "mouthcornerpullleft" | "liptracksmileleft" => "Smile_L",
        "smiler" | "mouthsmileright" | "mouthsmiler" | "mouthrightsmile" | "mouthcornerpullright" | "liptracksmileright" => "Smile_R",
        "frown" | "mouthfrown" | "fclmthsorrow" => "Frown",
        "mouthfrownleft" | "mouthfrownl" | "mouthleftsad" | "mouthcornerdepressorleft" => "MouthFrown_L",
        "mouthfrownright" | "mouthfrownr" | "mouthrightsad" | "mouthcornerdepressorright" => "MouthFrown_R",
        "jawopen" | "mouthopen" | "liptrackjawopen" | "openmouth" | "jawdrop" | "fclmtha" => "MouthOpen",
        "grinl" | "grinleft" | "mouthdimpleleft" | "mouthdimplel" => "Grin_L",
        "grinr" | "grinright" | "mouthdimpleright" | "mouthdimpler" => "Grin_R",
        "nosesnarl" | "nosesneer" | "growlmouth" => "NoseSnarl",
        "nosesneerleft" | "nosesneerl" => "NoseSneerLeft",
        "nosesneerright" | "nosesneerr" => "NoseSneerRight",
        "lippucker" | "mouthpucker" | "liptrackpoutpucker" | "mouthpout" | "pout" => "LipPucker",
        "cheekpuff" | "cheekpuffboth" | "ぷくー" => "CheekPuff",
        "cheekpuffleft" | "cheekpuffl" => "CheekPuffLeft",
        "cheekpuffright" | "cheekpuffr" => "CheekPuffRight",
        "blep" | "tongueout" | "liptracktongueextend" | "tongueextend" | "tonguelongstep1" | "ぺろっ" => "TongueOut",
        "earbackl" | "earbackleft" => "EarBack_L",
        "earbackr" | "earbackright" => "EarBack_R",
        "eardownl" | "eardownleft" => "EarDown_L",
        "eardownr" | "eardownright" => "EarDown_R",
        "earupl" | "earupleft" => "EarUp_L",
        "earupr" | "earupright" => "EarUp_R",
        "breathing" | "breathe" => "Breathing",
        "breathingbelly" => "BreathingBelly",
        _ => return Other,
    };
    Face(canonical)
}

pub(super) fn priority(name: &str, key: &str) -> u8 {
    let n = name.to_ascii_lowercase();
    if n.starts_with("eye") || n.starts_with("mouth") || n.starts_with("brow") || n.starts_with("jaw") || n.starts_with("nose") {
        3
    } else if key.eq_ignore_ascii_case(name) {
        2
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::{Binding::*, binding};
    #[test]
    fn tracking_and_handmade_names_drive_the_face() {
        for (src, dst) in [
            ("ARKit.eyeBlink_L", "Blink_L"),
            ("EyeClosedRight", "Blink_R"),
            ("SRanipal/Eye_Left_Wide", "EyeWide_L"),
            ("Mouth_Corner_Pull_Left", "Smile_L"),
            ("MouthDimpleRight", "Grin_R"),
            ("Pupil Smaller Anim", "PupilsSmall_L"),
            ("Brow Frown", "Eye_Angry_Both"),
            ("にっこり", "Smile"),
            ("ウィンク右", "Blink_R"),
        ] {
            assert_eq!(binding(src), Face(dst));
        }
        assert_eq!(binding("vrc.v_aa"), Viseme(10));
        assert_eq!(binding("Viseme_LT_OH"), Viseme(13));
        assert_eq!(binding("う"), Viseme(14));
        assert_eq!(binding("refit_blink_left"), Other);
    }
}
