//! Built-in type OIDs from PostgreSQL's `pg_type` catalog. They are fixed
//! across PostgreSQL versions.

/// Leaves a parameter's type for the server to infer.
pub(crate) const UNSPECIFIED: u32 = 0;
pub(crate) const BOOL: u32 = 16;
pub(crate) const BYTEA: u32 = 17;
pub(crate) const NAME: u32 = 19;
pub(crate) const INT8: u32 = 20;
pub(crate) const INT2: u32 = 21;
pub(crate) const INT4: u32 = 23;
pub(crate) const TEXT: u32 = 25;
#[cfg_attr(not(feature = "serde_json"), allow(dead_code))]
pub(crate) const JSON: u32 = 114;
pub(crate) const FLOAT4: u32 = 700;
pub(crate) const FLOAT8: u32 = 701;
pub(crate) const BPCHAR: u32 = 1042;
pub(crate) const VARCHAR: u32 = 1043;
pub(crate) const DATE: u32 = 1082;
pub(crate) const TIME: u32 = 1083;
pub(crate) const TIMESTAMP: u32 = 1114;
pub(crate) const TIMESTAMPTZ: u32 = 1184;
pub(crate) const INTERVAL: u32 = 1186;
pub(crate) const NUMERIC: u32 = 1700;
pub(crate) const UUID: u32 = 2950;
pub(crate) const JSONB: u32 = 3802;

/// Array types, `_element` in the catalog.
pub(crate) mod array {
    pub(crate) const BOOL: u32 = 1000;
    pub(crate) const BYTEA: u32 = 1001;
    pub(crate) const NAME: u32 = 1003;
    pub(crate) const INT2: u32 = 1005;
    pub(crate) const INT4: u32 = 1007;
    pub(crate) const TEXT: u32 = 1009;
    pub(crate) const BPCHAR: u32 = 1014;
    pub(crate) const VARCHAR: u32 = 1015;
    pub(crate) const INT8: u32 = 1016;
    pub(crate) const FLOAT4: u32 = 1021;
    pub(crate) const FLOAT8: u32 = 1022;
    pub(crate) const TIMESTAMP: u32 = 1115;
    pub(crate) const DATE: u32 = 1182;
    pub(crate) const TIME: u32 = 1183;
    pub(crate) const TIMESTAMPTZ: u32 = 1185;
    pub(crate) const INTERVAL: u32 = 1187;
    #[cfg_attr(not(feature = "serde_json"), allow(dead_code))]
    pub(crate) const JSON: u32 = 199;
    pub(crate) const NUMERIC: u32 = 1231;
    pub(crate) const UUID: u32 = 2951;
    pub(crate) const JSONB: u32 = 3807;
}
