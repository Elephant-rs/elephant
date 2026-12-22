# Milestone 05 — Mutations

## Status

Complete

## Target Version

`0.0.6`

## Goal

Adicionar ao Query Builder as operações de escrita do PostgreSQL: `INSERT`, `UPDATE` e `DELETE`, com `RETURNING` e `ON CONFLICT`.

Ao final deste milestone, o Elephant deve conseguir representar mutações tipadas, compilá-las para SQL PostgreSQL determinístico com bindings e executá-las pelo caminho de execução dos milestones 03 e 04.

O pipeline permanece o mesmo dos milestones anteriores:

```text
Query Builder
      ↓
AST
      ↓
PostgreSQL Compiler
      ↓
CompiledQuery
```

A compilação continua sem I/O e testável sem banco. A execução reaproveita o Executor do Milestone 04, sem lógica de execução específica de mutações.

---

# 1. Required Reading

Antes de implementar, siga `AGENTS.md`.

Leia:

1. `docs/architecture.md`
2. `docs/development.md`
3. `docs/milestones/01-query-core.md`
4. `docs/milestones/02-query-builder.md`
5. `docs/milestones/03-driver.md` e `docs/milestones/04-execution-pool.md`
6. este milestone

Inspecione a implementação atual de `src/query/`, `src/ast/` e `src/postgres/` antes de alterá-la.

---

# 2. Scope

Este milestone inclui:

* `INSERT` com uma linha;
* `INSERT` com várias linhas;
* `INSERT ... DEFAULT VALUES`;
* `INSERT ... SELECT`;
* `UPDATE ... SET`;
* `UPDATE ... FROM`;
* `DELETE`;
* `DELETE ... USING`;
* `RETURNING` tipado;
* `ON CONFLICT DO NOTHING`;
* `ON CONFLICT DO UPDATE`;
* referência a `EXCLUDED`;
* colunas anuláveis (`Column<Option<T>>`) e o valor `NULL` em escrita;
* proteção contra `UPDATE` e `DELETE` sem `WHERE` acidentais;
* execução de mutações (`execute`, e `all`/`one`/`optional` com `RETURNING`);
* testes de compilação para as garantias de tipo.

---

# 3. Target API

O Elephant deve suportar uma API conceitualmente equivalente a:

```rust
let query = db
    .insert_into(users)
    .values((
        users.name.set("John"),
        users.email.set("john@example.com"),
        users.active.set(true),
    ))
    .on_conflict(users.email)
    .do_update((
        users.name.set(excluded(users.name)),
    ))
    .returning((users.id, users.created_at));

let compiled = query.to_sql()?;
```

compilando para algo equivalente a:

```sql
INSERT INTO "users" ("name", "email", "active")
VALUES ($1, $2, $3)
ON CONFLICT ("email")
DO UPDATE SET "name" = EXCLUDED."name"
RETURNING "users"."id", "users"."created_at"
```

com bindings:

```text
$1 = "John"
$2 = "john@example.com"
$3 = true
```

Os nomes exatos dos métodos podem mudar se a implementação revelar uma API mais clara, desde que a semântica PostgreSQL continue previsível.

---

# 4. Atribuições Tipadas

Introduza uma representação tipada de atribuição de coluna, usada por `INSERT` e `UPDATE`.

Exemplo conceitual:

```rust
users.name.set("John")
users.age.set(users.age)        // expressão do mesmo tipo
```

Regras:

* o valor atribuído deve ser compatível com o tipo da coluna;
* valores do usuário viram parâmetros;
* colunas e expressões do mesmo tipo são aceitas sem criar bindings;
* atribuir um valor de tipo incompatível não compila.

A atribuição deve virar um nó semântico na AST. Ela não deve conter SQL renderizado.

---

# 5. Colunas Anuláveis

Escrever `NULL` exige representar colunas anuláveis.

Introduza `Column<Option<T>>` com estas regras:

* `set(None)` produz um parâmetro `NULL`;
* `set(valor)` aceita um valor compatível com `T`;
* comparações (`eq`, `gt`, ...) aceitam valores de `T`, mas não aceitam `None`;
* `is_null()` e `is_not_null()` continuam sendo a forma de testar `NULL`.

Comparar com `None` não deve compilar. A API deve continuar guiando o usuário para a semântica correta de `NULL` do SQL, como definido no Milestone 02.

Não introduza um sistema geral de metadados de nulidade. Isso pertence ao Milestone 06.

A decodificação de `Option<T>` já existe desde o Milestone 03.

---

# 6. INSERT

Suporte:

```rust
db.insert_into(users).values((users.name.set("John"), users.active.set(true)))
```

SQL equivalente:

```sql
INSERT INTO "users" ("name", "active") VALUES ($1, $2)
```

A lista de colunas é derivada das atribuições, na ordem em que aparecem.

Os nomes de coluna em `INSERT INTO ... (...)` não são qualificados pela tabela, porque o PostgreSQL não aceita essa forma.

---

# 7. INSERT com Várias Linhas

Suporte a inserção de várias linhas em uma única instrução:

```sql
INSERT INTO "users" ("name", "active")
VALUES ($1, $2), ($3, $4)
```

Todas as linhas precisam ter o mesmo conjunto de colunas, na mesma ordem.

Se a forma escolhida para a API não garantir isso pelo sistema de tipos, a violação deve virar um erro explícito na compilação da query (`CompileError`). Ela nunca deve gerar SQL inválido.

Uma lista vazia de linhas também deve virar um erro explícito, nunca `VALUES ()`.

---

# 8. INSERT DEFAULT VALUES

Suporte:

```sql
INSERT INTO "audit_log" DEFAULT VALUES
```

com uma API explícita. Uma inserção sem colunas não deve significar `DEFAULT VALUES` implicitamente.

---

# 9. INSERT ... SELECT

Suporte inserir o resultado de um `SELECT`:

```sql
INSERT INTO "archived_users" ("id", "name")
SELECT "users"."id", "users"."name" FROM "users" WHERE "users"."active" = $1
```

O tipo da projeção do `SELECT` deve ser compatível, em ordem e tipo, com as colunas de destino, sempre que isso for praticável pelo sistema de tipos.

A numeração de parâmetros deve continuar global entre a instrução externa e o `SELECT` interno.

---

# 10. UPDATE

Suporte:

```rust
db.update(users)
    .set((users.active.set(false), users.name.set("Anonymous")))
    .where_(users.id.eq(10))
```

SQL equivalente:

```sql
UPDATE "users" SET "active" = $1, "name" = $2 WHERE "users"."id" = $3
```

As colunas do lado esquerdo do `SET` não são qualificadas, porque o PostgreSQL não aceita essa forma.

---

# 11. UPDATE ... FROM

Suporte o `UPDATE ... FROM` do PostgreSQL:

```sql
UPDATE "orders" SET "status" = $1
FROM "users"
WHERE "orders"."user_id" = "users"."id" AND "users"."banned" = $2
```

---

# 12. DELETE

Suporte:

```rust
db.delete_from(users).where_(users.id.eq(10))
```

SQL equivalente:

```sql
DELETE FROM "users" WHERE "users"."id" = $1
```

---

# 13. DELETE ... USING

Suporte o `DELETE ... USING` do PostgreSQL:

```sql
DELETE FROM "sessions" USING "users"
WHERE "sessions"."user_id" = "users"."id" AND "users"."active" = $1
```

---

# 14. UPDATE e DELETE sem WHERE

Um `UPDATE` ou `DELETE` sem `WHERE` afeta todas as linhas da tabela.

Essa operação é válida, mas raramente é intencional.

O Elephant deve exigir uma escolha explícita para afetar todas as linhas, por exemplo:

```rust
db.delete_from(sessions).all_rows()
```

Opções aceitáveis:

* typestate que impede `to_sql()` sem `where_` ou `all_rows()`;
* um erro explícito (`CompileError`) quando nenhum dos dois foi informado.

Escolha a opção que produzir diagnósticos mais claros e documente a decisão.

---

# 15. RETURNING

Suporte `RETURNING` em `INSERT`, `UPDATE` e `DELETE`.

```rust
.returning((users.id, users.created_at))
```

`RETURNING` deve reaproveitar a mesma maquinaria de projeção tipada do `SELECT` (`IntoProjection`), preservando o tipo de saída da linha.

Uma mutação sem `RETURNING` não produz linhas. Ela aceita apenas `execute`, que devolve o número de linhas afetadas; `all`, `one` e `optional` não compilam para ela.

Uma mutação com `RETURNING` aceita `all`, `one` e `optional`, com o tipo de linha da projeção, como o `SELECT` no Milestone 04.

Aliases de expressão em `RETURNING` devem funcionar como no `SELECT`.

---

# 16. ON CONFLICT

Suporte:

```sql
ON CONFLICT ("email") DO NOTHING
ON CONFLICT ("email") DO UPDATE SET "name" = EXCLUDED."name"
ON CONFLICT ON CONSTRAINT "users_email_key" DO NOTHING
ON CONFLICT DO NOTHING
```

Regras:

* o alvo do conflito pode ser uma ou mais colunas da tabela de destino, ou o nome de uma constraint;
* o nome da constraint é um identificador, nunca um parâmetro;
* `DO UPDATE` exige um alvo de conflito, como no PostgreSQL. Essa regra deve ser garantida pela API ou virar um `CompileError`;
* `DO UPDATE` aceita um `WHERE` opcional.

---

# 17. EXCLUDED

Dentro de `ON CONFLICT DO UPDATE`, o PostgreSQL expõe a linha proposta como `EXCLUDED`.

Introduza uma forma tipada de referenciar `EXCLUDED."coluna"`, preservando o tipo da coluna:

```rust
users.name.set(excluded(users.name))
```

`EXCLUDED` é um conceito PostgreSQL. Ele deve ter uma representação semântica explícita na AST, não um alias de tabela textual.

---

# 18. AST

As mutações devem ser representadas semanticamente na AST, em estruturas próprias, por exemplo:

```text
InsertAst
UpdateAst
DeleteAst
```

Elas podem reaproveitar `Expression`, `SelectItem`, `Projection` e `SelectAst` existentes.

Não force `SELECT`, `INSERT`, `UPDATE` e `DELETE` em uma única estrutura genérica se isso deixar campos inválidos representáveis.

Se for útil para o compilador, um enum de instrução (por exemplo `Statement`) pode agrupar os tipos de AST.

---

# 19. Compilador

O compilador PostgreSQL passa a renderizar as quatro instruções.

Ele mantém:

* a numeração determinística de parâmetros;
* a numeração global entre instrução externa e subqueries;
* o escape de identificadores;
* a ausência de interpolação de valores.

---

# 20. Query Inspection

Toda mutação deve expor:

```rust
let compiled = query.to_sql()?;
```

com o mesmo `CompiledQuery` do `SELECT`.

---

# 21. Execução

Mutações executam pelas mesmas operações e pelos mesmos executores do Milestone 04 (conexão, pool e transação).

Não duplique a lógica de execução: o Executor continua consumindo `CompiledQuery`.

---

# 22. Testing Requirements

Os testes devem cobrir pelo menos:

* `INSERT` de uma linha;
* `INSERT` de várias linhas e ordem dos bindings;
* `INSERT` com linhas de colunas diferentes (erro);
* `INSERT` com lista vazia (erro);
* `INSERT DEFAULT VALUES`;
* `INSERT ... SELECT` e numeração global de parâmetros;
* `UPDATE` com uma e várias atribuições;
* `UPDATE` com atribuição de coluna para coluna sem binding;
* `UPDATE ... FROM`;
* `DELETE`;
* `DELETE ... USING`;
* `UPDATE` e `DELETE` sem `WHERE` (rejeição ou erro);
* `all_rows()` explícito;
* `RETURNING` com coluna única, tupla e alias;
* `ON CONFLICT DO NOTHING` com e sem alvo;
* `ON CONFLICT ON CONSTRAINT`;
* `ON CONFLICT DO UPDATE` com `EXCLUDED`;
* `ON CONFLICT DO UPDATE ... WHERE`;
* `set(None)` em coluna anulável;
* escape de identificadores em colunas, tabelas e constraints;
* valores com aparência de SQL continuando como parâmetros;
* compilação determinística.

Testes com PostgreSQL (`#[ignore]`, como no Milestone 03):

* `INSERT ... RETURNING` devolvendo linhas tipadas;
* `UPDATE` e `DELETE` com `execute` e contagem de linhas;
* `ON CONFLICT DO NOTHING` e `DO UPDATE` contra uma constraint real;
* violação de unique produzindo `DatabaseError` com SQLSTATE `23505` e o nome da constraint;
* `set(None)` gravando `NULL` de fato;
* mutações dentro de uma transação desfeita por rollback;
* valores com aparência de SQL armazenados literalmente.

---

# 23. Compile-Time Tests

Verifique pelo menos que:

```text
Column<i32>.set(i32)                compila
Column<Option<i32>>.set(None)       compila
Column<i32>.set(&str)               não compila
Column<i32>.set(None)               não compila
Column<Option<i32>>.eq(None)        não compila
excluded(Column<T>) em SET de T     compila
excluded(Column<T>) em SET de U     não compila
```

Cada teste negativo deve ter um teste positivo equivalente, e cada um deve ser verificado para garantir que falha pelo motivo esperado.

---

# 24. Security Expectations

Continuam valendo as regras do Milestone 02:

* valores de `SET`, `VALUES` e `WHERE` são parâmetros;
* tabelas, colunas, aliases e nomes de constraint usam escape de identificador;
* nenhum valor é interpolado no SQL.

---

# 25. Out of Scope

Não implemente:

* `MERGE`;
* CTEs com mutações (`WITH ... INSERT`), que pertencem ao Milestone 08;
* mapeamento de structs para `INSERT`, que pertence ao Milestone 06;
* macros procedurais.

---

# 26. Acceptance Criteria

## INSERT

* [x] `INSERT` de uma linha é suportado.
* [x] `INSERT` de várias linhas é suportado.
* [x] Linhas inconsistentes nunca geram SQL inválido.
* [x] Lista vazia de linhas nunca gera `VALUES ()`.
* [x] `DEFAULT VALUES` é explícito.
* [x] `INSERT ... SELECT` é suportado.

## UPDATE e DELETE

* [x] `UPDATE ... SET` é suportado.
* [x] `UPDATE ... FROM` é suportado.
* [x] `DELETE` é suportado.
* [x] `DELETE ... USING` é suportado.
* [x] Afetar todas as linhas exige uma escolha explícita.

## RETURNING e ON CONFLICT

* [x] `RETURNING` é suportado nas três mutações.
* [x] `RETURNING` preserva o tipo da projeção.
* [x] `ON CONFLICT DO NOTHING` é suportado.
* [x] `ON CONFLICT DO UPDATE` é suportado.
* [x] `ON CONFLICT ON CONSTRAINT` é suportado.
* [x] `EXCLUDED` tem representação semântica e tipada.

## Tipos

* [x] Atribuições são tipadas.
* [x] Colunas anuláveis aceitam `NULL` em escrita.
* [x] Comparação com `None` é rejeitada.
* [x] Atribuições incompatíveis são rejeitadas na compilação.

## Arquitetura

* [x] Mutações são representadas na AST, sem SQL renderizado.
* [x] O Query Builder não renderiza SQL.
* [x] A construção de queries não faz I/O.
* [x] A execução reaproveita o Executor do Milestone 04.
* [x] Mutações sem `RETURNING` não aceitam `all`.
* [x] Os internos da AST continuam privados.

## Testes

* [x] Os testes exigidos existem.
* [x] As garantias de tipo têm testes de compilação.
* [x] A numeração global de parâmetros é testada.
* [x] A compilação determinística é testada.
* [x] Os testes de integração exigidos existem e passam contra PostgreSQL.

## Qualidade

* [x] `cargo fmt --check` passa.
* [x] `cargo clippy --all-targets --all-features -- -D warnings` passa.
* [x] `cargo test` passa.

---

# 27. Definition of Done

O milestone está completo quando o Elephant consegue expressar o `INSERT ... ON CONFLICT DO UPDATE ... RETURNING` da seção 3, compilando sem PostgreSQL para SQL equivalente e bindings na ordem `"John"`, `"john@example.com"`, `true`, e executando-o contra um PostgreSQL real, com o resultado de `RETURNING` tipado.

A implementação também deve demonstrar:

* `INSERT` de várias linhas;
* `INSERT ... SELECT`;
* `UPDATE ... FROM`;
* `DELETE ... USING`;
* proteção contra `UPDATE`/`DELETE` sem `WHERE`;
* `RETURNING` tipado;
* colunas anuláveis em escrita.

Os seguintes comandos devem passar:

```text
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo test -- --ignored   (com ELEPHANT_TEST_DATABASE_URL definido)
```

Não comece o Milestone 06 automaticamente.

---

# 28. Decisões de Implementação

* **API:** `db.insert_into(t).values(..)`, `.values_many(..)`, `.default_values()`, `.columns(..).select(query)`; `db.update(t).set(..)`; `db.delete_from(t)`. `ON CONFLICT` com `.on_conflict_do_nothing()`, `.on_conflict(colunas)` ou `.on_conflict_on_constraint(nome)`, seguidos de `.do_nothing()`, `.do_update(..)` ou `.do_update_where(.., predicado)`. `DO UPDATE` só existe depois de escolhido um alvo.
* **UPDATE/DELETE sem WHERE:** typestate. `update(t).set(..)` e `delete_from(t)` produzem `UnfilteredUpdate` e `UnfilteredDelete`, que não têm `to_sql` nem execução; `.where_(..)` ou `.all_rows()` produzem a query executável. O diagnóstico do compilador nomeia o tipo (`no method named to_sql found for struct UnfilteredUpdate`), e a AST representa "todas as linhas" como um caso explícito (`RowFilter::AllRows`).
* **INSERT de várias linhas:** linhas com colunas diferentes e lista vazia são `CompileError::InconsistentInsertRow` e `CompileError::EmptyInsert`, verificados no compilador.
* **Colunas anuláveis:** `Column<Option<T>>` compara com valores de `T` e com colunas de `T` (nos dois sentidos), nunca com `None`. `set` aceita valores, colunas e expressões do tipo, e `None` apenas para colunas anuláveis (trait `Assign`).
* **RETURNING:** reaproveita `IntoProjection`; `returning_all()` produz `Row`. Sem `RETURNING`, o tipo de linha é `NoReturning`, e `all`/`one`/`optional` não compilam, com uma nota que indica `execute`.
* **INSERT ... SELECT:** o tipo da projeção precisa ser exatamente o das colunas de destino, em ordem.
