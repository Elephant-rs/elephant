# Milestone 06 — Typed Schema

## Status

Complete

## Target Version

`0.0.7`

## Goal

Eliminar o boilerplate de schema e enriquecer os metadados de tabela com informações PostgreSQL, sem mover a semântica de queries para fora do núcleo do Elephant.

Hoje, uma tabela é declarada manualmente:

```rust
let users = Table::new("users");
let id = users.column::<i32>("id");
let name = users.column::<String>("name");
```

Ao final deste milestone, o usuário deve poder declarar:

```rust
#[derive(Table)]
#[table(name = "users")]
struct User {
    #[column(primary_key)]
    id: i32,
    name: String,
    email: String,
    deleted_at: Option<i64>,
}
```

e escrever queries como:

```rust
db.select((User::id, User::name))
    .from(User::table())
    .where_(User::deleted_at.is_null())
```

Com a execução já disponível (milestones 03 e 04), structs que derivam `Table` também podem ser usadas como tipo de linha de resultados.

---

# 1. Required Reading

Antes de implementar, siga `AGENTS.md`.

Leia:

1. `docs/architecture.md`, em especial as seções 7, 8, 32, 33 e 45
2. `docs/development.md`
3. os milestones 01 a 05
4. este milestone

---

# 2. Scope

Este milestone inclui:

* metadados de tipo PostgreSQL para tipos Rust;
* metadados de coluna: tipo, nulidade, chave primária e valor padrão;
* metadados de chave estrangeira (relações);
* crate de macros procedurais `elephant-macros`;
* `#[derive(Table)]`;
* colunas tipadas acessíveis como `User::id`;
* `INSERT` a partir de uma struct;
* decodificação de linhas em structs que derivam `Table`;
* testes de compilação para a macro e para as garantias de tipo.

---

# 3. Metadados de Tipo PostgreSQL

Introduza uma forma de associar tipos Rust a tipos PostgreSQL.

Conceitualmente:

```text
bool    → boolean
i16     → smallint
i32     → integer
i64     → bigint
f32     → real
f64     → double precision
String  → text
Vec<u8> → bytea
Option<T> → T anulável
```

Esses metadados servem para:

* documentar e validar o schema;
* informar os tipos de parâmetro no `Parse` e validar a decodificação (milestones 03 e 04);
* alimentar introspecção e diff de schema (Milestone 09).

Regras:

* o mapeamento pertence à camada de Schema;
* nomes de tipo PostgreSQL são dados conhecidos do Elephant, nunca SQL arbitrário;
* não adicione tipos que exigem dependências externas (UUID, datas, JSON, numeric). Eles pertencem ao Milestone 08;
* não introduza abstrações de dialeto.

`i8` não tem tipo PostgreSQL correspondente. Avalie remover o suporte a `i8` em `ColumnValue`, introduzido no Milestone 01, e documente a decisão.

---

# 4. Metadados de Coluna

Uma coluna passa a carregar, além de tabela, nome e tipo Rust:

* o tipo PostgreSQL;
* se é anulável;
* se faz parte da chave primária;
* se tem valor padrão no banco (`DEFAULT`, identidade, serial).

A nulidade deve ser derivada de `Option<T>`, não declarada duas vezes.

Os metadados devem ser inspecionáveis pela API pública apenas na medida em que as ferramentas do Elephant (migrations, CLI) precisarem deles. Prefira visibilidade interna quando possível.

---

# 5. Colunas como Constantes Associadas

`User::id` exige que colunas possam ser construídas em contexto `const`.

Hoje `Identifier` e `Table` guardam `String`, o que impede isso.

Adapte as primitivas de schema para aceitar nomes estáticos, por exemplo com `Cow<'static, str>` ou um tipo equivalente, preservando:

* o suporte a nomes dinâmicos (`Table::new(String)`) já existente;
* o escape de identificadores;
* a separação entre identificadores e valores.

Essa refatoração é justificada pelo requisito concreto de `User::id`. Não refatore outras partes do schema.

---

# 6. Crate de Macros

Macros procedurais exigem um crate separado.

Introduza um workspace com:

```text
elephant
elephant-macros
```

Regras (arquitetura, seção 45):

* `elephant-macros` gera metadados e implementações consumidos pelo Elephant;
* `elephant-macros` não é dono de semântica de query;
* `elephant` reexporta a macro, de forma que o usuário dependa de um único crate;
* a reexportação pode ficar atrás de uma feature `derive`, ativa por padrão.

O crate de macros não tem dependências: ele usa apenas a API `proc_macro` da biblioteca padrão para ler a struct e gerar código (arquitetura, seção 27). A sintaxe aceita pela macro é limitada às structs com campos nomeados e aos atributos documentados, o que mantém o parsing manual pequeno e testável.

---

# 7. derive(Table)

`#[derive(Table)]` gera:

* a tabela (`User::table()` ou equivalente);
* uma coluna tipada por campo (`User::id: Column<i32>`);
* os metadados de coluna da seção 4.

Atributos mínimos:

```text
#[table(name = "...")]
#[table(schema = "...")]
#[column(name = "...")]
#[column(primary_key)]
#[column(default)]
#[column(references = "tabela.coluna")]
#[column(skip)]
```

Regras:

* o nome da tabela é obrigatório ou derivado de uma regra documentada; não invente pluralização implícita;
* o nome da coluna é o nome do campo, a menos que `#[column(name)]` diga outra coisa;
* atributos inválidos geram erros de compilação claros, apontando para o atributo;
* a macro não gera métodos de persistência no modelo.

---

# 8. Sem Active Record

A macro não pode gerar APIs como:

```rust
user.save()
User::find(1)
User::create(...)
```

Modelos representam dados e schema. As operações no banco começam pela API de queries do Elephant (arquitetura, seção 34).

---

# 9. Relações

`#[column(references = "users.id")]` registra uma chave estrangeira nos metadados.

Regras (arquitetura, seção 33):

* relações são metadados de schema;
* relações não geram queries ocultas;
* relações não geram carregamento automático;
* JOINs continuam explícitos.

O tipo da coluna de origem deve ser compatível com o da coluna referenciada. Se isso puder ser verificado em tempo de compilação sem complexidade excessiva, verifique. Caso contrário, documente a limitação.

---

# 10. INSERT a partir de Struct

Permita inserir uma struct que deriva `Table`, ou uma struct de inserção dedicada:

```rust
db.insert_into(User::table()).value(&new_user)
```

Regras:

* colunas com `#[column(default)]` podem ser omitidas por uma struct de inserção dedicada, permitindo que o banco gere o valor;
* a lista de colunas segue a ordem dos campos;
* os valores viram parâmetros;
* a API se integra ao `INSERT` do Milestone 05, sem duplicar sua lógica de compilação.

Avalie uma macro separada (`#[derive(Insertable)]`) apenas se `derive(Table)` não conseguir atender aos dois casos de forma clara.

---

# 11. Decodificação em Structs

`derive(Table)` gera a implementação do trait de mapeamento de linhas do Milestone 04 (`FromRow` ou equivalente), de forma que:

```rust
let users: Vec<User> = db.select_all().from(User::table()).all(&database).await?;
```

funcione sem decodificação manual. A correspondência entre colunas e campos é por nome, e uma coluna ausente é `DecodeError`.

---

# 12. Compatibilidade com a API Manual

A declaração manual (`Table::new`, `Table::column`) continua suportada.

A macro deve gerar o mesmo tipo de `Column<T>` usado manualmente. Não crie uma hierarquia paralela de tipos.

---

# 13. Testing Requirements

Teste pelo menos:

* mapeamento de cada tipo Rust suportado para seu tipo PostgreSQL;
* nulidade derivada de `Option<T>`;
* `derive(Table)` com nome de tabela e schema;
* renomeação de coluna;
* chave primária, `default` e `skip`;
* metadados de chave estrangeira;
* queries do Milestone 02 escritas com `User::coluna`;
* `INSERT` a partir de struct, com e sem colunas `default`;
* compatibilidade com tabelas declaradas manualmente;
* escape de identificadores vindos de atributos;
* decodificação de linhas em structs contra PostgreSQL (`#[ignore]`).

---

# 14. Compile-Time Tests

Verifique pelo menos que:

* `User::age.eq(18)` compila quando `age: i32`;
* `User::age.eq("18")` não compila;
* um atributo desconhecido gera erro de compilação legível;
* `#[derive(Table)]` em enum ou struct de tupla gera erro de compilação legível;
* um campo com tipo sem mapeamento PostgreSQL gera erro de compilação legível.

Erros de macro precisam ser verificados pela mensagem, não apenas pela falha. Sem dependências de teste, isso pode ser feito com testes `compile_fail` cujo motivo é conferido compilando cada snippet e verificando a mensagem do compilador, como nos milestones anteriores.

---

# 15. Out of Scope

Não implemente:

* tipos UUID, data/hora, JSON, numeric e arrays (Milestone 08);
* introspecção, diff de schema e migrations (Milestone 09);
* carregamento de relações;
* validação de dados no modelo.

---

# 16. Acceptance Criteria

## Schema

* [x] Tipos Rust têm metadados de tipo PostgreSQL.
* [x] A nulidade é derivada de `Option<T>`.
* [x] Colunas carregam chave primária, default e tipo PostgreSQL.
* [x] Chaves estrangeiras são representadas como metadados.
* [x] Colunas podem ser constantes associadas.
* [x] A API manual continua funcionando.

## Macros

* [x] Existe o crate `elephant-macros`.
* [x] `elephant` reexporta a macro.
* [x] `derive(Table)` gera tabela, colunas e metadados.
* [x] Os atributos documentados são suportados.
* [x] Atributos inválidos geram erros legíveis.
* [x] A macro não contém semântica de query.
* [x] A macro não gera APIs de Active Record.

## Escrita

* [x] `INSERT` a partir de struct é suportado.
* [x] Colunas com default podem ser omitidas.
* [x] Linhas podem ser decodificadas em structs que derivam `Table`.

## Arquitetura

* [x] Schema não depende do Query Builder.
* [x] Relações não geram queries ocultas.
* [x] A macro não contém lógica de execução.

## Testes e Qualidade

* [x] Os testes exigidos existem.
* [x] Os erros de macro são testados pela mensagem.
* [x] `cargo fmt --check` passa.
* [x] `cargo clippy --all-targets --all-features -- -D warnings` passa.
* [x] `cargo test` passa em todo o workspace.

---

# 17. Definition of Done

O milestone está completo quando a query da Definition of Done do Milestone 02 pode ser escrita com structs que derivam `Table` (`User::id`, `Post::user_id`, `User::table()`) e compila para o mesmo SQL e os mesmos bindings, sem PostgreSQL rodando.

Os seguintes comandos devem passar no workspace:

```text
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
```

Não comece o Milestone 07 automaticamente.

---

# 18. Decisões de Implementação

* **Workspace:** `elephant` e `elephant-macros` (sem dependências, parsing manual sobre `proc_macro`). `elephant` reexporta `Table` atrás da feature `derive`, ativa por padrão; `default-members` faz `cargo test` cobrir os dois crates.
* **Constantes:** `Identifier` guarda `Cow<'static, str>`. `Table::new_static`, `Table::with_schema_static`, `Column::new_static` e os modificadores `primary_key()`, `with_default()` e `references(..)` são `const fn`. A API dinâmica (`Table::new`, `table.column(..)`) não mudou.
* **Metadados:** o tipo PostgreSQL e a nulidade vêm de `T: PostgresType` (selado; `Option<T>` é a forma anulável). Chave primária, default e chave estrangeira ficam na própria `Column<T>`. `Column::schema()` e `TableSchema::columns()` expõem `ColumnSchema` para as ferramentas do Milestone 09.
* **Gerado pelo derive:** constantes `User::campo`, `User::table()`, `TableSchema`, `FromRow` (por nome de coluna; campos `skip` recebem `Default`) e `Insertable` (`insert_into(..).value(&x)` e `values_from(..)`). Nenhum método de persistência.
* **Struct de inserção:** uma segunda struct com `#[derive(Table)]` para a mesma tabela, sem as colunas que o banco preenche. Não foi necessário um `derive(Insertable)` separado.
* **Chaves estrangeiras:** `references = "tabela.coluna"` (ou `schema.tabela.coluna`) é metadado textual; a compatibilidade de tipo com a coluna referenciada **não** é verificada, porque a referência não nomeia um tipo Rust.
* **Erros da macro:** apontam para o atributo ou campo (atributo desconhecido, enum ou struct de tupla, struct genérica, tipo sem mapeamento, nome de tabela ausente, `references` malformado). As mensagens foram conferidas compilando cada caso; os doctests `compile_fail` garantem a falha.
* **`i8` e `isize`:** removidos de `ColumnValue`, porque o PostgreSQL não tem tipo de coluna correspondente (e `isize` depende da plataforma). Continuam aceitos por `Value::from` no SQL bruto.
* **Campo chamado `table`:** é recusado com uma mensagem que sugere renomear o campo e usar `#[column(name = "table")]`, porque colidiria com `table()`.
