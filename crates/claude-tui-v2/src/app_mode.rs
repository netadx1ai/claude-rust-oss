#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppMode {
    #[default]
    Input,
    Streaming,
    PermissionPrompt,
    ToolExecution,
    Settings,
    ModelPicker,
    ThemePicker,
    HistorySearch,
    TodoPanel,
    DiffDialog,
    Transcript,
    Autocomplete,
    UserQuestionPrompt,
    Elicitation,
    MessageSelector,
    PluginDialog,
}
