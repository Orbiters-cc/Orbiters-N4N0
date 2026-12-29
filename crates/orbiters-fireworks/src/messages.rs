//! The thanks message in the app's languages. English and French are the owner's own, word for word.
use crate::Message;

/// The app's language tags.
pub const TAGS: [&str; 11] = ["en", "ja", "fr", "es", "pt-BR", "ko", "pl", "zh-Hans", "ru", "de", "en-x-furry"];

/// The message for a tag; English for one that is not known.
pub fn message(tag: &str) -> Message {
    let (word, lines) = match tag {
        "ja" => ("ありがとう", ["N4N0を使ってくれて\u{200b}ありがとう！", "2027年も、\u{200b}私が共有している\u{200b}ツールも、\u{200b}たくさん\u{200b}楽しんで\u{200b}もらえたら\u{200b}うれしいです\u{a0}<3", "あなたにとって\u{200b}最高の一年に\u{200b}なりますように\u{a0}:D"]),
        "fr" => ("Merci", ["Merci d'utiliser N4N0\u{a0}!", "Profites bien de 2027 et de tous les ptits outils que je share\u{a0}<3", "Bonne année et plein de bonnes choses pour l'année à venir\u{a0}:D"]),
        "es" => ("Gracias", ["¡Gracias por usar N4N0!", "Espero que disfrutes mucho de 2027 y de todas las herramientas que comparto\u{a0}<3", "Te deseo lo mejor para este nuevo año\u{a0}:D"]),
        "pt-BR" => ("Valeu", ["Valeu por usar o N4N0!", "Espero que você curta muito 2027 e todas as ferramentas que eu compartilho\u{a0}<3", "Te desejo tudo de melhor neste novo ano\u{a0}:D"]),
        "ko" => ("고마워요", ["N4N0를 사용해 줘서 고마워요!", "2027년도, 제가 나누는 모든 도구들도 즐겁게 누려 주길 바라요\u{a0}<3", "다가오는 한 해에 좋은 일만 가득하길 바랄게요\u{a0}:D"]),
        "pl" => ("Dzięki", ["Dzięki, że używasz N4N0!", "Mam nadzieję, że 2027 rok i wszystkie narzędzia, którymi się dzielę, sprawią Ci dużo radości\u{a0}<3", "Życzę Ci wszystkiego najlepszego w nadchodzącym roku\u{a0}:D"]),
        "zh-Hans" => ("谢谢", ["谢谢你使用 N4N0！", "希望你喜欢 2027 年，\u{200b}也喜欢我分享的\u{200b}所有工具\u{a0}<3", "祝你在新的一年里\u{200b}一切都好\u{a0}:D"]),
        "ru" => ("Спасибо", ["Спасибо, что пользуешься N4N0!", "Надеюсь, тебя порадуют и 2027 год, и все инструменты, которыми я делюсь\u{a0}<3", "Желаю тебе всего самого лучшего в новом году\u{a0}:D"]),
        "de" => ("Danke", ["Danke, dass du N4N0 benutzt!", "Ich hoffe, du hast viel Freude an 2027 und an all den Tools, die ich teile\u{a0}<3", "Ich wünsche dir nur das Beste für das neue Jahr\u{a0}:D"]),
        "en-x-furry" => ("Thanks", ["Thanks for using N4N0, floof\u{a0}!", "Paws crossed you'll enjoy 2027 and all the tools I'm sharing\u{a0}<3", "Wishing you a pawsome year to come\u{a0}:D"]),
        _ => ("Thanks", ["Thanks for using N4N0\u{a0}!", "Hope you'll enjoy 2027 and all the tools I'm sharing\u{a0}<3", "Wish you the best for the year to come\u{a0}:D"]),
    };
    Message { word, lines }
}
