# Milestone 04 — Execution & Pool

## Status

Complete

## Target Version

`0.0.5`

## Goal

Construir, sobre a conexão do Milestone 03, a experiência de execução do Elephant: resultados tipados a partir da projeção, operações de execução explícitas, pool de conexões, um handle `Database` e transações.

Ao final deste milestone, uma aplicação deve conseguir:

```rust
let database = Database::connect(
    PoolOptions::new().max_connections(10),
    "postgres://app:secret@localhost:5432/app",
).await?;

let rows: Vec<(i32, String)> = db
    .select((&users.id, &users.name))
    .from(users.table.clone())
    .where_(users.active.eq(true))
    .all(&database)
    .await?;

let mut tx = database.transaction().await?;
let total: i64 = db.select(count(&users.id)).from(users.table.clone()).one(&mut tx).await?;
tx.commit().await?;
```

---

# 1. Required Reading

Antes de implementar, siga `AGENTS.md`.

Leia:

1. `docs/architecture.md`, em especial as seções 22, 23, 28, 29, 31 e 35
2. `docs/development.md`
3. os milestones 01 a 03 e a implementação do Milestone 03

---

# 2. Scope

Este milestone inclui:

* resultados tipados a partir de `SelectQuery<O>`;
* um trait de mapeamento de linhas para structs (`FromRow` ou equivalente);
* operações de execução `all`, `one`, `optional` e `execute`;
* pool de conexões;
* handle `Database`;
* transações e níveis de isolamento;
* savepoints;
* a abstração de executor que permite executar a mesma query em conexão, pool e transação.

---

# 3. Resultados Tipados

`SelectQuery<O>` já carrega o tipo da linha. A execução deve produzir valores de `O`:

```rust
let rows: Vec<(i32, String)> = query.all(&database).await?;
```

Regras:

* tuplas de projeção decodificam para tuplas Rust, usando o decoder do Milestone 03;
* `SelectQuery<AllColumns>` produz `Row`;
* o número de colunas recebidas é verificado contra o esperado, e a diferença é `DecodeError`;
* a informação de tipo do resultado é carregada separadamente da AST (arquitetura, seção 31). Não leve genéricos para dentro da AST nem do compilador.

## Nulidade

Agregações (`sum`, `avg`, `min`, `max`) devolvem `NULL` para entradas vazias. Colunas do lado anulável de `LEFT`, `RIGHT` e `FULL JOIN` também podem ser `NULL`.

Hoje os tipos de saída do Milestone 02 não refletem isso. Resolva de forma explícita, por exemplo:

* fazer `sum`, `avg`, `min` e `max` produzirem `Expression<Option<T>>` no tipo de saída;
* ou permitir que o usuário peça `Option<T>` para qualquer item da projeção e documentar que a decodificação de `NULL` em `T` é `DecodeError`.

A decisão deve ser documentada e testada contra PostgreSQL. Se ela exigir mudança nos tipos públicos do Milestone 02, faça a mudança de forma focada e registre no CHANGELOG.

---

# 4. Mapeamento para Structs

Introduza um trait de mapeamento de linhas (`FromRow` ou equivalente):

* implementado para `Row`, para os tipos decodificáveis e para tuplas;
* implementável manualmente por structs do usuário;
* a implementação automática por derive pertence ao Milestone 06.

---

# 5. Operações de Execução

Operações explícitas e visíveis (arquitetura, seção 35):

```text
all       todas as linhas
one       exatamente uma linha; zero ou mais de uma é erro
optional  zero ou uma linha; mais de uma é erro
execute   número de linhas afetadas
```

Regras:

* `all`, `one` e `optional` estão disponíveis para `SELECT` e para SQL bruto (com `Row` ou com um tipo informado pelo usuário);
* `execute` está disponível para SQL bruto. Mutações do Query Builder ganham `execute` no Milestone 05;
* o erro de `one` e `optional` informa quantas linhas vieram;
* o Executor consome `CompiledQuery` e não reconstrói a AST (arquitetura, seção 22);
* a compilação (`to_sql`) continua disponível e sem I/O.

---

# 6. Executor

Agora existem três contextos concretos de execução: `Connection`, `Database` (pool) e `Transaction`. Este é o requisito concreto que justifica a abstração de executor (arquitetura, seção 23).

Regras:

* a mesma query executa nos três contextos sem duplicar o Query Builder;
* a abstração é pequena: enviar um `CompiledQuery` e devolver linhas ou contagem;
* o Query Builder não depende de pool, transação ou conexão;
* conexões dedicadas adquiridas do pool também são executores.

---

# 7. Pool

Responsabilidades (arquitetura, seção 28):

* criar conexões;
* adquirir e devolver conexões;
* mínimo e máximo de conexões;
* timeout de aquisição;
* timeout de ociosidade;
* tempo de vida máximo da conexão;
* detecção de conexões quebradas;
* encerramento gracioso.

Regras:

* a aquisição é justa: quem espera há mais tempo recebe primeiro;
* uma conexão marcada como quebrada (Milestone 03) é descartada, nunca devolvida;
* uma conexão devolvida com transação aberta passa por `ROLLBACK` antes de ser reutilizada, ou é descartada;
* estado compartilhado entre tasks é um requisito concreto aqui. O desenho de sincronização precisa ser explicado, e `Arc<Mutex<...>>` não é usado como solução padrão sem justificativa (`AGENTS.md`, seção 20);
* não adicione uma dependência de pool genérico (`deadpool`, `bb8`, `r2d2`) sem antes avaliar se o pool deve pertencer ao Elephant (arquitetura, seção 27).

Erros de pool usam `PoolError` (timeout de aquisição, pool fechado).

---

# 8. Database

`Database` é o handle de alto nível da aplicação:

* é criado a partir das opções de conexão e de pool;
* é barato de clonar e compartilhar entre tasks;
* executa queries adquirindo uma conexão do pool por execução;
* abre transações;
* oferece uma conexão dedicada (`acquire`) para casos que precisam de sessão fixa.

`Elephant` continua sendo a entrada do Query Builder, sem I/O. Avalie se `Database` também deve oferecer os métodos de construção (`database.select(...)`) e documente a decisão. A construção de queries precisa continuar testável sem banco.

---

# 9. Transações

API alvo (arquitetura, seção 29):

```rust
let mut tx = database.transaction().await?;
// ... execuções com &mut tx
tx.commit().await?;
```

Regras:

* `commit` e `rollback` consomem a transação;
* uma transação descartada sem `commit` é desfeita. `Drop` não pode ser assíncrono: documente o mecanismo (por exemplo, a conexão é marcada e recebe `ROLLBACK` antes de voltar ao pool);
* níveis de isolamento `READ COMMITTED`, `REPEATABLE READ` e `SERIALIZABLE`;
* `READ ONLY` e `DEFERRABLE`;
* transações também podem ser abertas em uma `Connection` dedicada;
* transações não alteram a semântica do Query Builder.

Falhas de serialização (`40001`) e deadlocks (`40P01`) devem ser fáceis de identificar no erro. Não implemente retry automático.

---

# 10. Savepoints

Suporte savepoints aninhados:

```rust
let mut savepoint = tx.savepoint().await?;
savepoint.rollback().await?;
```

Nomes de savepoint são gerados de forma determinística pela profundidade, e são identificadores, nunca valores.

---

# 11. Testing Requirements

Testes sem rede:

* decodificação de tuplas a partir de linhas montadas em memória;
* contagem de colunas incompatível;
* máquina de estados do pool (aquisição, devolução, timeout, fechamento, descarte de conexão quebrada), com relógio controlável se necessário;
* geração de nomes de savepoint.

Testes com PostgreSQL (`#[ignore]`, como no Milestone 03):

* `all`, `one` e `optional` com resultados tipados;
* `one` com zero e com duas linhas;
* `SELECT *` produzindo `Row`;
* struct com `FromRow` manual;
* nulidade de agregações sobre tabela vazia e de `LEFT JOIN` sem correspondência;
* a mesma query executada em `Connection`, `Database` e `Transaction`;
* pool com mais tasks concorrentes do que conexões;
* timeout de aquisição;
* conexão quebrada (backend encerrado com `pg_terminate_backend`) descartada, com a próxima aquisição funcionando;
* commit, rollback e rollback implícito ao descartar a transação;
* savepoints aninhados;
* `SERIALIZABLE` com conflito produzindo `40001`;
* encerramento gracioso do pool.

---

# 12. Out of Scope

Não implemente:

* mutações no Query Builder (Milestone 05);
* derive de `FromRow` (Milestone 06);
* TLS, cache de statements, cancelamento, timeouts de statement e tracing (Milestone 07);
* retry automático de transações;
* réplicas de leitura.

---

# 13. Acceptance Criteria

## Resultados

* [x] `SelectQuery<O>` produz valores de `O`.
* [x] `SELECT *` e SQL bruto produzem `Row`.
* [x] Structs podem implementar o mapeamento de linhas.
* [x] A nulidade de agregações e de joins está resolvida e documentada.
* [x] A informação de tipo não entrou na AST.

## Execução

* [x] `all`, `one`, `optional` e `execute` funcionam.
* [x] A mesma query executa em conexão, pool e transação.
* [x] O Executor consome `CompiledQuery`.

## Pool e Database

* [x] Mínimo, máximo e os timeouts funcionam.
* [x] Conexões quebradas são descartadas.
* [x] Conexões com transação aberta nunca voltam ao pool como estão.
* [x] O encerramento gracioso funciona.
* [x] `Database` executa queries, abre transações e fornece conexões dedicadas.

## Transações

* [x] Commit, rollback e rollback implícito funcionam.
* [x] Níveis de isolamento, `READ ONLY` e `DEFERRABLE` funcionam.
* [x] Savepoints aninhados funcionam.

## Arquitetura

* [x] A construção de queries continua sem I/O.
* [x] O Query Builder não depende de pool, transação ou conexão.

## Testes e Qualidade

* [x] Os testes exigidos existem e passam.
* [x] Cada dependência nova foi avaliada e justificada.
* [x] `cargo test` passa sem PostgreSQL.
* [x] `cargo fmt --check` passa.
* [x] `cargo clippy --all-targets --all-features -- -D warnings` passa.

---

# 14. Definition of Done

O milestone está completo quando, contra um PostgreSQL real:

1. a query da Definition of Done do Milestone 02 devolve `Vec<(i32, String, i64)>` pelo `Database`;
2. mais tasks concorrentes do que o máximo de conexões executam queries sem erro;
3. uma transação com várias execuções é commitada, e outra é desfeita ao ser descartada.

Os seguintes comandos devem passar:

```text
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo test -- --ignored   (com ELEPHANT_TEST_DATABASE_URL definido)
```

Não comece o Milestone 05 automaticamente.

---

# 15. Decisões de Implementação

* **Nulidade:** `all`, `one` e `optional` decodificam no tipo exato da projeção. `all_as`, `one_as` e `optional_as` aceitam o mesmo formato com qualquer item envolto em `Option` (relação `FromProjection<O>`, verificada em tempo de compilação). Decodificar `NULL` em `T` sem `Option` é `DecodeError::UnexpectedNull`, com o nome da coluna. Os tipos do Milestone 02 não mudaram.
* **Structs:** `FromRow` é implementado à mão (derive no Milestone 06). Para `SELECT *` e SQL bruto, `all_as::<Struct>` aceita qualquer `FromRow`.
* **Executor:** trait selado, implementado para `&Database`, `&mut Connection`, `&mut PooledConnection`, `&mut Transaction` e `&mut Savepoint`. O contexto é sempre um argumento explícito da operação (`query.all(&database)`), e as operações ficam em `src/execution/`, fora do Query Builder.
* **Database:** não oferece métodos de construção. `Elephant` continua sendo a única entrada do Query Builder, sem I/O.
* **Pool:** próprio, sem crate de pool. Um `tokio::sync::Semaphore` (FIFO, portanto justo) controla quem pode ter uma conexão; um `std::sync::Mutex`, nunca segurado durante `.await`, guarda a fila ociosa. Dependências novas: apenas as features `sync` e `time` do tokio.
* **Rollback implícito:** `Drop` agenda um `ROLLBACK` (ou `ROLLBACK TO SAVEPOINT` + `RELEASE`) que roda antes da próxima instrução da sessão, no pool ou em conexão dedicada. Uma sessão devolvida ao pool ainda dentro de transação recebe o mesmo tratamento; uma sessão com troca interrompida é descartada.
* **Conexões encerradas pelo servidor:** detectadas sem bloqueio ao sair do pool (socket fechado ou bytes não solicitados, como o `FATAL` de `pg_terminate_backend`) e substituídas.
* **COMMIT em transação abortada:** o PostgreSQL responde `ROLLBACK`; o Elephant transforma isso em `TransactionError::RolledBack`.
* **Encerramento:** `Database::close` recusa novas aquisições, acorda quem espera com `PoolError::Closed`, fecha as conexões ociosas com `Terminate` e descarta as em uso quando forem devolvidas.

