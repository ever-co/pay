-- SPDX-License-Identifier: Apache-2.0
-- Ever ID (ZITADEL at auth.ever.co) is a dashboard sign-in provider next to Rauthy, whose
-- subject stays in `oidc_subject`. An Ever ID subject is a different identity from a Rauthy
-- subject, so it is bound in its own column: the first Ever ID
-- sign-in with a user's verified e-mail binds it, and another Ever ID subject with that e-mail is
-- refused. A user reached through either provider with the same verified e-mail is the same user.
alter table ever_pay_user add column ever_id_subject text unique;
