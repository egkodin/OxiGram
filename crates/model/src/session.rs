pub mod rounds;

use std::future::Future;

use futures::FutureExt as _;
use td_api::enums::OptionValue;
use td_api::functions::{SetOption, SetProfilePhoto, SetTdlibParameters};
use td_api::types::{
    InputChatPhotoStatic, InputFileLocal, OptionValueBoolean, OptionValueInteger, OptionValueString,
};
pub use tg::ClientId;
use tg::TdError;

use crate::secret::Secret;

/// Sends the user's actions to TDLib. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Session {
    client: tg::Client,
    views: Views,
    pub(crate) rounds: Option<rounds::Outbox>,
}

/// Whether showing messages tells Telegram they were seen, which reads them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Views {
    #[default]
    Report,
    /// Browsing reads nothing: for checking the app on a real account.
    Withhold,
}

/// Whether the user is at the app, shown to others as "online".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Online,
    Offline,
}

/// Which Telegram servers to use.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Environment {
    #[default]
    Production,
    /// Telegram's test servers, with separate accounts.
    Test,
}

/// What TDLib needs before anything else (`setTdlibParameters`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameters {
    pub environment: Environment,
    pub database_directory: String,
    pub files_directory: String,
    /// Where TDLib keeps downloaded language packs.
    pub language_pack_database: String,
    pub api_id: i32,
    pub api_hash: Secret,
    /// IETF tag of the system language.
    pub system_language: String,
    /// Must not be empty: TDLib refuses the parameters.
    pub device_model: String,
    pub system_version: String,
    pub application_version: String,
    pub views: Views,
}

/// A request TDLib did not complete.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(transparent)]
pub struct RequestError(#[from] TdError);

impl RequestError {
    pub(crate) fn td_error(&self) -> Option<(i32, &str)> {
        match &self.0 {
            TdError::Td { code, message } => Some((*code, message)),
            _ => None,
        }
    }

    pub(crate) fn definitely_rejected(&self) -> bool {
        matches!(self.0, TdError::Td { code, .. } if code != 500 && code != 503)
            || matches!(self.0, TdError::Encode(_))
    }

    pub fn invalid_database_key(&self) -> bool {
        matches!(self.0, TdError::Td { code: 401, .. })
    }

    /// Server details for a local error dialog. They can contain private data.
    #[must_use]
    pub fn user_message(&self) -> String {
        match &self.0 {
            TdError::Td { code, message } => format!("TDLib error {code}: {message}"),
            error => error.to_string(),
        }
    }
}

pub(crate) fn done(result: Result<td_api::types::Ok, tg::TdError>) -> Result<(), RequestError> {
    result.map(drop).map_err(RequestError::from)
}

impl Session {
    #[must_use]
    pub fn new(client: tg::Client) -> Self {
        Self {
            client,
            views: Views::default(),
            rounds: None,
        }
    }

    #[must_use]
    pub fn with_views(self, views: Views) -> Self {
        Self { views, ..self }
    }

    #[must_use]
    pub fn overloaded(&self) -> bool {
        self.client.overloaded()
    }

    pub fn client_id(&self) -> ClientId {
        self.client.id()
    }

    pub(crate) fn views(&self) -> Views {
        self.views
    }

    /// Answers `authorizationStateWaitTdlibParameters`. Every database is on,
    /// so the account and its chats survive restarts. Language packs come
    /// from tdesktop's localization target, so their keys match `i18n`.
    pub fn set_parameters(
        &self,
        parameters: &Parameters,
        key: &Secret,
    ) -> impl Future<Output = Result<(), RequestError>> + Send + use<> {
        let target = self.set_option("localization_target", "tdesktop");
        let database = self.set_option(
            "language_pack_database_path",
            &parameters.language_pack_database,
        );
        let notifications = self.client.request(&SetOption {
            name: "notification_group_count_max".to_owned(),
            value: Some(Box::new(OptionValue::Integer(OptionValueInteger {
                value: 25,
            }))),
        });
        let tdlib = self
            .client
            .request(&SetTdlibParameters {
                use_test_dc: parameters.environment == Environment::Test,
                database_directory: parameters.database_directory.clone(),
                files_directory: parameters.files_directory.clone(),
                database_encryption_key: key.expose().to_owned(),
                use_file_database: true,
                use_chat_info_database: true,
                use_message_database: true,
                use_secret_chats: true,
                api_id: parameters.api_id,
                api_hash: parameters.api_hash.expose().to_owned(),
                system_language_code: parameters.system_language.clone(),
                device_model: parameters.device_model.clone(),
                system_version: parameters.system_version.clone(),
                application_version: parameters.application_version.clone(),
            })
            .map(|result| result.map(drop).map_err(RequestError));
        // TDLib answers options only once it takes the parameters, so their
        // rejection comes first.
        async move {
            tdlib.await?;
            target.await?;
            database.await?;
            if notifications.await.is_err() {
                tracing::warn!("TDLib did not enable desktop notifications");
            }
            Ok(())
        }
    }

    pub async fn encrypt_database(&self, key: &Secret) -> Result<(), RequestError> {
        done(
            self.client
                .request(&td_api::functions::SetDatabaseEncryptionKey {
                    new_encryption_key: key.expose().to_owned(),
                })
                .await,
        )
    }

    /// Sets a string option, such as `language_pack_id`.
    pub fn set_option(
        &self,
        name: &str,
        value: &str,
    ) -> impl Future<Output = Result<(), RequestError>> + Send + use<> {
        self.client
            .request(&SetOption {
                name: name.to_owned(),
                value: Some(Box::new(OptionValue::String(OptionValueString {
                    value: value.to_owned(),
                }))),
            })
            .map(|result| result.map(drop).map_err(RequestError))
    }

    /// Tells Telegram whether the user is here (TDLib's `online` option,
    /// tdesktop's `account.updateStatus`); TDLib repeats it while online.
    pub fn set_presence(
        &self,
        presence: Presence,
    ) -> impl Future<Output = Result<(), RequestError>> + Send + use<> {
        self.client
            .request(&SetOption {
                name: "online".to_owned(),
                value: Some(Box::new(OptionValue::Boolean(OptionValueBoolean {
                    value: presence == Presence::Online,
                }))),
            })
            .map(|result| result.map(drop).map_err(RequestError))
    }

    /// Sets the signed-in user's photo from a local image file.
    pub fn set_profile_photo(
        &self,
        path: &str,
    ) -> impl Future<Output = Result<(), RequestError>> + Send + use<> {
        self.client
            .request(&SetProfilePhoto {
                photo: Box::new(td_api::enums::InputChatPhoto::Static(
                    InputChatPhotoStatic {
                        photo: Box::new(td_api::enums::InputFile::Local(InputFileLocal {
                            path: path.to_owned(),
                        })),
                    },
                )),
                is_public: false,
            })
            .map(|result| result.map(drop).map_err(RequestError))
    }

    pub(crate) fn client(&self) -> &tg::Client {
        &self.client
    }
}
