use std::{sync::Arc, time::Duration};

use actix_web::{rt, web};
use serenity::{
    all::{
        ActivityData, ButtonStyle, Client, CommandDataOption, CommandDataOptionValue,
        CommandInteraction, CommandOptionType, Context, CreateActionRow, CreateAttachment,
        CreateAutocompleteResponse, CreateButton, CreateCommand, CreateCommandOption,
        CreateInteractionResponse, EditInteractionResponse, EventHandler, GatewayIntents, GuildId,
        Interaction, Permissions, Ready, UserId,
    },
    async_trait,
};

use crate::{
    badges::{TEXT, TextBadge},
    edits::{self, Problem, Swap},
    owners::BadgeList,
    players,
    settings::BotSettings,
    uploads::{self, Refusal, Reply, Upload},
};

pub const COMMAND: &str = "badge";
pub const REMOVE_COMMAND: &str = "remove";
pub const PICTURE_COMMAND: &str = "picture";

const PLAYER: &str = "player";
const BADGE: &str = "badge";
const TEXT_COMMAND: &str = "textbadge";
const WORDS: &str = "text";
const COLOUR: &str = "colour";
const BOLD: &str = "bold";
const ITALIC: &str = "italic";
const UNDERLINE: &str = "underline";
const STRIKETHROUGH: &str = "strikethrough";
const ADD: &str = "add";
const DELETE: &str = "delete";
const NAME: &str = "name";
const FILE: &str = "picture";
const PREVIEW: &str = "preview.png";
const STATUS: &str = "Boosting your dye luck";
const RETRY_PAUSE: Duration = Duration::from_secs(60);
const REPLACE: &str = "Replace";
const REPLACE_TIME: Duration = Duration::from_secs(5 * 60);
const MOST_CHOICES: usize = 25;

const NOT_ALLOWED: &str = "Only the owner of Dyeluxe can change badges.";

pub struct Bot {
    pub owner: UserId,
    pub server: GuildId,
    pub badges: web::Data<BadgeList>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub id: String,
    pub name: String,
}

impl Choice {
    fn new(id: &str, name: &str) -> Choice {
        Choice {
            id: id.to_owned(),
            name: name.to_owned(),
        }
    }
}

pub async fn run(settings: BotSettings, badges: web::Data<BadgeList>) {
    let bot = Arc::new(Bot {
        owner: settings.owner.into(),
        server: settings.server.into(),
        badges,
    });
    loop {
        if let Err(error) = connect(&settings.token, bot.clone()).await {
            eprintln!("The Discord bot stopped: {error}");
        }
        rt::time::sleep(RETRY_PAUSE).await;
    }
}

async fn connect(token: &str, bot: Arc<Bot>) -> serenity::Result<()> {
    Client::builder(token, GatewayIntents::empty())
        .event_handler_arc(bot)
        .activity(ActivityData::custom(STATUS))
        .await?
        .start()
        .await
}

#[async_trait]
impl EventHandler for Bot {
    async fn ready(&self, context: Context, ready: Ready) {
        println!("{} is online on Discord", ready.user.name);
        let commands = vec![
            create_give_command(),
            create_remove_command(),
            create_text_command(),
            create_picture_command(),
        ];
        if let Err(error) = self.server.set_commands(&context.http, commands).await {
            eprintln!("Could not add the commands to the Discord server: {error}");
        }
    }

    async fn interaction_create(&self, context: Context, interaction: Interaction) {
        let (command, result) = match &interaction {
            Interaction::Command(command) => (command, self.answer(&context, command).await),
            Interaction::Autocomplete(command) => (command, self.suggest(&context, command).await),
            _ => return,
        };
        if let Err(error) = result {
            eprintln!("Could not answer /{}: {error}", command.data.name);
        }
    }
}

impl Bot {
    pub fn allows(&self, user: UserId, server: Option<GuildId>) -> bool {
        user == self.owner && server == Some(self.server)
    }

    pub fn list_choices(&self, command: &str) -> Vec<Choice> {
        let names = self.badges.list_names();
        let pictures = names.iter().map(|name| Choice::new(name, name));
        match command {
            REMOVE_COMMAND => [Choice::new(TEXT, "Text badge")]
                .into_iter()
                .chain(pictures)
                .collect(),
            _ => pictures.collect(),
        }
    }

    async fn suggest(
        &self,
        context: &Context,
        command: &CommandInteraction,
    ) -> serenity::Result<()> {
        let choices = match command.data.autocomplete() {
            Some(option) if self.allows(command.user.id, command.guild_id) => {
                narrow(self.list_choices(&command.data.name), option.value)
            }
            _ => Vec::new(),
        };
        let answer = choices
            .into_iter()
            .fold(CreateAutocompleteResponse::new(), |answer, choice| {
                answer.add_string_choice(choice.name, choice.id)
            });
        command
            .create_response(context, CreateInteractionResponse::Autocomplete(answer))
            .await
    }

    async fn answer(
        &self,
        context: &Context,
        command: &CommandInteraction,
    ) -> serenity::Result<()> {
        command.defer_ephemeral(context).await?;
        let mut reply = self.obey(command).await;
        loop {
            let mut response = EditInteractionResponse::new()
                .content(reply.text)
                .components(create_buttons(reply.swap.as_ref()));
            if let Some(preview) = reply.preview {
                response = response.new_attachment(CreateAttachment::bytes(preview, PREVIEW));
            }
            let message = command.edit_response(context, response).await?;
            let Some(swap) = reply.swap else {
                return Ok(());
            };
            let click = message
                .await_component_interaction(context)
                .author_id(self.owner)
                .timeout(REPLACE_TIME)
                .await;
            let Some(click) = click else {
                let without_button = EditInteractionResponse::new().components(Vec::new());
                command.edit_response(context, without_button).await?;
                return Ok(());
            };
            click
                .create_response(context, CreateInteractionResponse::Acknowledge)
                .await?;
            reply = self.replace_badge(swap).await;
        }
    }

    async fn obey(&self, command: &CommandInteraction) -> Reply {
        if !self.allows(command.user.id, command.guild_id) {
            return Reply::new(NOT_ALLOWED);
        }
        if command.data.name == PICTURE_COMMAND {
            self.change_pictures(command).await
        } else {
            self.change_badge(command).await
        }
    }

    async fn change_badge(&self, command: &CommandInteraction) -> Reply {
        let player = read_option(command, PLAYER);
        let badge = self.read_choice(command, BADGE);
        let text = read_text_badge(command);
        let name = command.data.name.clone();
        let badges = self.badges.clone();
        let result = web::block(move || match name.as_str() {
            REMOVE_COMMAND => edits::remove_badge(&badges, &player, &badge, players::find),
            TEXT_COMMAND => edits::give_text(&badges, &player, text, players::find),
            _ => edits::give_badge(&badges, &player, &badge, players::find),
        })
        .await
        .unwrap_or(Err(Problem::NotSaved));
        explain(result)
    }

    async fn replace_badge(&self, swap: Swap) -> Reply {
        let badges = self.badges.clone();
        let result = web::block(move || edits::replace(&badges, swap))
            .await
            .unwrap_or(Err(Problem::NotSaved));
        explain(result)
    }

    async fn change_pictures(&self, command: &CommandInteraction) -> Reply {
        let badges = self.badges.clone();
        let result = if is_deleting(command) {
            let name = self.read_choice(command, NAME);
            web::block(move || uploads::delete(&badges, &name, players::find)).await
        } else {
            let name = read_option(command, NAME);
            let Some(upload) = read_upload(command) else {
                return Reply::new(Refusal::NotDownloaded.to_string());
            };
            web::block(move || uploads::add(&badges, &name, &upload, uploads::download)).await
        };
        result
            .unwrap_or(Err(Refusal::NotSaved))
            .unwrap_or_else(|refusal| Reply::new(refusal.to_string()))
    }

    fn read_choice(&self, command: &CommandInteraction, option: &str) -> String {
        let given = read_option(command, option);
        find_choice(&self.list_choices(&command.data.name), &given)
    }
}

pub fn explain(result: Result<String, Problem>) -> Reply {
    match result {
        Ok(text) => Reply::new(text),
        Err(Problem::AlreadyWears(swap)) if swap.old != swap.new => Reply {
            text: swap.ask(),
            preview: None,
            swap: Some(*swap),
        },
        Err(problem) => Reply::new(problem.to_string()),
    }
}

fn create_buttons(swap: Option<&Swap>) -> Vec<CreateActionRow> {
    swap.map(|_| {
        CreateActionRow::Buttons(vec![
            CreateButton::new(REPLACE)
                .label(REPLACE)
                .style(ButtonStyle::Primary),
        ])
    })
    .into_iter()
    .collect()
}

pub fn narrow(choices: Vec<Choice>, typed: &str) -> Vec<Choice> {
    let typed = typed.trim().to_lowercase();
    choices
        .into_iter()
        .filter(|choice| choice.name.to_lowercase().contains(&typed))
        .take(MOST_CHOICES)
        .collect()
}

pub fn find_choice(choices: &[Choice], given: &str) -> String {
    let given = given.trim();
    choices
        .iter()
        .find(|choice| {
            choice.id.eq_ignore_ascii_case(given) || choice.name.eq_ignore_ascii_case(given)
        })
        .map_or(given, |choice| &choice.id)
        .to_owned()
}

fn create_badge_option(description: &str) -> CreateCommandOption {
    CreateCommandOption::new(CommandOptionType::String, BADGE, description)
        .required(true)
        .set_autocomplete(true)
}

fn create_player_option() -> CreateCommandOption {
    CreateCommandOption::new(
        CommandOptionType::String,
        PLAYER,
        "Minecraft name or UUID",
    )
    .required(true)
}

fn create_text_command() -> CreateCommand {
    let words = CreateCommandOption::new(
        CommandOptionType::String,
        WORDS,
        "What the badge says, up to 24 characters",
    );
    let colour = CreateCommandOption::new(
        CommandOptionType::String,
        COLOUR,
        "Any hex colour, like #FF66AA. White if left out",
    );
    let command = CreateCommand::new(TEXT_COMMAND)
        .description("Give a player a badge with your own text")
        .default_member_permissions(Permissions::ADMINISTRATOR)
        .add_option(create_player_option())
        .add_option(words.required(true))
        .add_option(colour);
    [BOLD, ITALIC, UNDERLINE, STRIKETHROUGH]
        .into_iter()
        .fold(command, |command, style| {
            command.add_option(CreateCommandOption::new(
                CommandOptionType::Boolean,
                style,
                format!("Turns {style} on"),
            ))
        })
}

fn create_give_command() -> CreateCommand {
    CreateCommand::new(COMMAND)
        .description("Put a badge on a player")
        .default_member_permissions(Permissions::ADMINISTRATOR)
        .add_option(create_player_option())
        .add_option(create_badge_option("The badge to put on"))
}

fn create_remove_command() -> CreateCommand {
    let badge = create_badge_option("The badge to take off");
    let remove = CreateCommandOption::new(
        CommandOptionType::SubCommand,
        BADGE,
        "Take a badge off a player",
    )
    .add_sub_option(create_player_option())
    .add_sub_option(badge);
    CreateCommand::new(REMOVE_COMMAND)
        .description("Take a badge off a player")
        .default_member_permissions(Permissions::ADMINISTRATOR)
        .add_option(remove)
}

fn create_picture_command() -> CreateCommand {
    let new_name = CreateCommandOption::new(
        CommandOptionType::String,
        NAME,
        "Up to 24 of a-z, 0-9 and _",
    );
    let file = CreateCommandOption::new(CommandOptionType::Attachment, FILE, "A PNG picture");
    let old_name = CreateCommandOption::new(
        CommandOptionType::String,
        NAME,
        "The picture to delete",
    );
    let add = CreateCommandOption::new(
        CommandOptionType::SubCommand,
        ADD,
        "Upload a picture to use as a badge",
    )
    .add_sub_option(new_name.required(true))
    .add_sub_option(file.required(true));
    let delete = CreateCommandOption::new(
        CommandOptionType::SubCommand,
        DELETE,
        "Delete an uploaded picture",
    )
    .add_sub_option(old_name.required(true).set_autocomplete(true));
    CreateCommand::new(PICTURE_COMMAND)
        .description("Add or delete badge pictures")
        .default_member_permissions(Permissions::ADMINISTRATOR)
        .add_option(add)
        .add_option(delete)
}

fn is_deleting(command: &CommandInteraction) -> bool {
    command
        .data
        .options
        .first()
        .is_some_and(|option| option.name == DELETE)
}

fn read_upload(command: &CommandInteraction) -> Option<Upload> {
    let id = list_options(command)
        .iter()
        .find_map(|option| match option.value {
            CommandDataOptionValue::Attachment(id) => Some(id),
            _ => None,
        })?;
    let file = command.data.resolved.attachments.get(&id)?;
    Some(Upload {
        address: file.url.clone(),
        size: file.size.into(),
    })
}

fn list_options(command: &CommandInteraction) -> &[CommandDataOption] {
    match command.data.options.first().map(|option| &option.value) {
        Some(CommandDataOptionValue::SubCommand(options)) => options,
        _ => &command.data.options,
    }
}

fn read_option(command: &CommandInteraction, name: &str) -> String {
    list_options(command)
        .iter()
        .find(|option| option.name == name)
        .and_then(|option| option.value.as_str())
        .unwrap_or_default()
        .to_owned()
}

fn is_on(command: &CommandInteraction, name: &str) -> bool {
    list_options(command)
        .iter()
        .any(|option| option.name == name && option.value.as_bool() == Some(true))
}

fn read_text_badge(command: &CommandInteraction) -> TextBadge {
    TextBadge {
        text: read_option(command, WORDS),
        colour: read_option(command, COLOUR),
        bold: is_on(command, BOLD),
        italic: is_on(command, ITALIC),
        underline: is_on(command, UNDERLINE),
        strikethrough: is_on(command, STRIKETHROUGH),
    }
}
