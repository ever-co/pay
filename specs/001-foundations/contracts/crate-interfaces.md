# Contract: the foundation crates' public surface (001)

*What specs 002–008 may rely on. Signatures are indicative Rust; the crate docs (`cargo doc`) are the
truth. A breaking change here is a spec change.*

## `ever-pay-core` (T0)
```rust
Money::from_minor(minor: i64, c: Currency) -> Money          // no float constructor exists
Money::checked_add(self, Money) -> Result<Money>             // currency mismatch / overflow → Err
Money::parse("29.06", Currency::Usd) -> Result<Money>        // decimal string in, never f64
Rate::parse(&RateSpec { amount: "120.00", currency: USD, per: "hour" }) -> Result<Rate>  // num=10, den=3
Rate::accrue(&self, delta_ns: i64) -> Result<i128>           // checked multiply, one division
Accrued::to_money_floor(self) -> (Money, i64 /* residue, 0 ≤ r < 10⁹ */)
Instant::from_ns(i64), Instant::to_rfc3339(), Duration::parse_iso("PT60S")
Id::parse(IdKind::Flow, "flow_01J…"), Id::display(IdKind)
trait TimeIdProvider: Send + Sync { fn now_ns(&self) -> i64; fn next_id(&self) -> Id; }
enum MoneyCommand { … }   // closed; data-model §1
EventEnvelope, EventType::ALL, EverPayError { slug, status, … }
```

## `ever-pay-db` (T2)
```rust
pool::connect(url: &str) -> Result<PgPool>                   // exits with a clear error if Postgres is down
migrate::apply(&PgPool, &[MigrationSet]) -> Result<()>       // sets: core, ledger, p_<plugin>
outbox::write(&mut Transaction, topic: &str, ty: EventType, payload, public_payload) -> Result<i64 /* seq */>
jobs::upsert(&mut Transaction, kind, subject, run_at, test_clock: Option<Id>, payload) -> Result<()>
jobs::claim(&PgPool, kind: &[&str], test_clock: Option<Id>, limit) -> Result<Vec<Job>>   // SKIP LOCKED
testdb::fresh() -> Result<TestDb>                           // ever_pay_test_<ulid>; dropped on Drop
```

## `ever-pay-ledger` (T2)
```rust
trait LedgerBackend {
    async fn post(&self, tx: &mut Transaction, entry: NewEntry) -> Result<EntryId>;   // zero-sum, one currency
    async fn hold(&self, tx, NewHold) -> Result<HoldId>;
    async fn post_hold(&self, tx, HoldId, amount_minor: i64) -> Result<EntryId>;      // one-shot, ≤ held
    async fn void_hold(&self, tx, HoldId) -> Result<()>;
    async fn balance(&self, key: &AccountKey) -> Result<Balance>;                       // one-row read
}
verify::run(&PgPool) -> Result<VerifyReport>   // per shard: chain breaks (shard, seq), total mismatches
```
The ledger connection is a type only `engine` and rail event handlers can construct; `plugin-api`
exposes no path to it.

## `ever-pay-plugin-api` (T1) / `ever-pay-plugin-host` (T3)
```rust
trait Plugin: Send + Sync { fn id(&self) -> &'static str; fn register(&self, r: &mut Registrar) -> Result<()>; }
Registrar::{route, migrations, job_kind, event_type, service, capability}
struct Effects { money: Vec<MoneyCommand>, events: Vec<EventEnvelope>, jobs: Vec<JobSpec> }
PluginHost::boot(plugins: Vec<Box<dyn Plugin>>) -> Result<PluginHost>   // zero plugins is valid
PluginHost::enabled() -> &[PluginInfo]                                   // read by `/v1/meta` (spec 004 FR-037)
PluginHost::apply(&self, tx, Effects) -> Result<()>                      // all or nothing
```

## `ever-pay-server` binary (T5, `crates/server`) — subcommands owned by this feature
`ever-pay-server migrate` · `ever-pay-server verify-ledger [--shard <s>]` (exit 1 and the shard and seq on a
break) · `ever-pay-server plugins dump`. Spec 004 adds `serve`, `openapi`, `dev-key`, `pipes`; spec 007
adds the developer commands.
