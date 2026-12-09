use crate::{
    Result,
    engine::{exec::Exec, mir},
};
use toasty_core::driver::{ExecResponse, Rows};

impl Exec<'_> {
    #[cfg_attr(
        feature = "schemata",
        schemata_macro::mutate("Exec::exec_assert_no_rows")
    )]
    pub(super) async fn exec_assert_no_rows(
        &mut self,
        action: &mir::AssertNoRows,
    ) -> Result<ExecResponse> {
        let response = self.vars.load(action.input).await?;
        let rows = response.values.collect_as_value().await?;

        if !rows.is_list_empty() {
            return Err(toasty_core::Error::foreign_key_violation(
                action.message.clone(),
            ));
        }

        Ok(ExecResponse::from_rows(Rows::Value(rows)))
    }
}
