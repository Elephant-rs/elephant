# Milestone 08 — Advanced PostgreSQL

## Status

Complete

## Target Version

`0.0.9`

## Goal

Cobrir os recursos do PostgreSQL que fazem parte da identidade do Elephant (arquitetura, seção 19): tipos ricos, CTEs, window functions, operadores PostgreSQL, locking e recursos de sessão.

Este milestone é amplo. Ele está dividido em grupos independentes (seções 3 a 9), que podem ser implementados e validados um de cada vez, na ordem apresentada. Cada grupo deve passar pelos quality gates antes do seguinte começar.

---

# 1. Required Reading

Antes de implementar, siga `AGENTS.md`.

Leia:

1. `docs/architecture.md`, em especial as seções 19, 20 e 21
2. `docs/development.md`
3. os milestones 01 a 07
4. a documentação do PostgreSQL de cada recurso implementado

---

# 2. Scope

Grupos deste milestone:

1. tipos adicionais;
2. expressões PostgreSQL;
3. composição de queries;
4. window functions e agregação avançada;
5. JSON e JSONB;
6. locking;
7. recursos de sessão: `COPY`, `LISTEN`/`NOTIFY` e advisory locks.

Princípios para todos os grupos:

* recursos PostgreSQL usam a terminologia do PostgreSQL;
* cada recurso tem representação semântica na AST e renderização no compilador;
* valores continuam sendo parâmetros;
* nenhuma abstração de dialeto é introduzida;
* um recurso que não couber bem na AST pode ficar disponível apenas por SQL bruto, com a decisão documentada.

---

# 3. Grupo 1 — Tipos Adicionais

Adicione suporte (metadados de schema, codificação e decodificação) a:

```text
uuid                       uuid::Uuid
date, time, timestamp,     tipos de data/hora (avaliar `time` ou `chrono`)
timestamptz, interval
numeric                    tipo decimal (avaliar `rust_decimal` ou tipo próprio)
json, jsonb                serde_json::Value e tipos serializáveis
arrays                     Vec<T> para os tipos suportados
enums PostgreSQL           enums Rust, via derive
```

Regras:

* cada tipo que exige dependência externa fica atrás de uma feature com o nome do crate (`uuid`, `time`/`chrono`, `rust_decimal`, `serde_json`);
* para data/hora, escolha uma biblioteca padrão e justifique. Suportar as duas é aceitável apenas atrás de features separadas;
* `numeric` precisa decodificar `NaN` e valores fora do alcance do tipo Rust como `DecodeError`, nunca com perda silenciosa de precisão;
* com `numeric` disponível, resolva os casos deixados em aberto no Milestone 02: `sum(bigint)` e `avg` de inteiros;
* `timestamp` (sem fuso) e `timestamptz` são tipos Rust distintos;
* enums PostgreSQL usam um derive (`#[derive(PgEnum)]` ou equivalente) em `elephant-macros`.

---

# 4. Grupo 2 — Expressões PostgreSQL

Suporte:

```text
CASE WHEN ... THEN ... ELSE ... END
COALESCE, NULLIF, GREATEST, LEAST
NOT
BETWEEN
EXISTS (subquery)
subquery escalar como expressão
= ANY(array), <> ALL(array)
IS DISTINCT FROM, IS NOT DISTINCT FROM
operadores aritméticos (+, -, *, /, %) para tipos numéricos
concatenação de texto (||)
CAST (::tipo) tipado
funções de texto comuns: lower, upper, length, trim
now(), current_date
```

Regras:

* expressões preservam o tipo Rust (`Expression<T>`);
* operações aritméticas só existem para tipos numéricos compatíveis;
* `CAST` exige um mapeamento conhecido de tipo de destino, nunca texto arbitrário;
* funções novas usam a representação geral de chamada de função do Milestone 02, sem uma variante de AST por função;
* `= ANY($1)` com um array como parâmetro único é a alternativa recomendada ao `IN` para listas grandes. Documente a diferença.

---

# 5. Grupo 3 — Composição de Queries

Suporte:

```text
WITH (CTE)
WITH RECURSIVE
CTE com mutação (WITH ... INSERT/UPDATE/DELETE ... RETURNING)
UNION, UNION ALL, INTERSECT, EXCEPT
subquery em FROM (tabela derivada) com alias
LATERAL
JOIN ... USING
```

Regras:

* uma CTE pode ser referenciada como tabela tipada, com colunas tipadas derivadas da projeção;
* operações de conjunto exigem projeções de tipo compatível;
* a numeração de parâmetros continua global em toda a instrução, incluindo CTEs e tabelas derivadas;
* o alias de uma tabela derivada é obrigatório, como no PostgreSQL.

---

# 6. Grupo 4 — Window Functions e Agregação Avançada

Suporte:

```text
OVER (PARTITION BY ... ORDER BY ...)
row_number, rank, dense_rank, lag, lead, first_value, last_value
agregações existentes como window functions
FILTER (WHERE ...) em agregações
string_agg, array_agg, bool_and, bool_or
count(*) com representação semântica explícita
ORDER BY com NULLS FIRST / NULLS LAST
GROUP BY ROLLUP, CUBE, GROUPING SETS (opcional, se couber sem complexidade excessiva)
```

Frames (`ROWS BETWEEN ...`) são opcionais. Se não forem implementados, documente a limitação.

---

# 7. Grupo 5 — JSON e JSONB

Suporte os operadores de JSONB mais usados:

```text
->, ->>          acesso por chave e por índice
#>, #>>          acesso por caminho
@>, <@           contém / está contido
?, ?|, ?&        existência de chave
jsonb_build_object, jsonb_agg
```

Regras:

* chaves e caminhos são parâmetros, não texto interpolado;
* `->>` produz `Expression<String>` (anulável); `->` produz uma expressão JSON;
* em SQL, `?` é um operador e não conflita com os parâmetros `$N` do PostgreSQL. Teste esse caso explicitamente.

---

# 8. Grupo 6 — Locking

Suporte as cláusulas de lock de linha no `SELECT`:

```text
FOR UPDATE
FOR NO KEY UPDATE
FOR SHARE
FOR KEY SHARE
OF tabela
NOWAIT
SKIP LOCKED
```

Combinações inválidas (por exemplo, `NOWAIT` junto com `SKIP LOCKED`) devem ser impossíveis pela API ou virar `CompileError`.

---

# 9. Grupo 7 — Recursos de Sessão

## COPY

* `COPY ... FROM STDIN` e `COPY ... TO STDOUT` nos formatos texto e CSV;
* a API usa streams assíncronos, sem carregar todos os dados na memória;
* o formato binário é opcional.

## LISTEN / NOTIFY

* `LISTEN`/`UNLISTEN` em uma conexão dedicada;
* stream de `NotificationResponse`;
* `NOTIFY` com payload como parâmetro (via `pg_notify`);
* nomes de canal são identificadores.

## Advisory Locks

* `pg_advisory_lock`, `pg_try_advisory_lock`, `pg_advisory_unlock` e as variantes `_xact`;
* a API deixa claro se o lock é de sessão ou de transação;
* um lock de sessão nunca volta ao pool sem ser liberado.

---

# 10. Extensões

Extensões como PostGIS e pgvector não fazem parte deste milestone.

Se algum grupo exigir um ponto de extensão (por exemplo, registrar tipos customizados), introduza apenas o mínimo necessário pelo requisito concreto. Não crie um sistema de plugins (arquitetura, seção 20).

---

# 11. Testing Requirements

Para cada grupo:

* testes de compilação SQL e bindings, sem banco;
* testes de compilação (`compile_fail`) para as garantias de tipo introduzidas;
* testes de integração contra PostgreSQL, com `#[ignore]`, que executam cada recurso e verificam o resultado;
* round-trip de codificação e decodificação para cada tipo novo, incluindo `NULL`, valores extremos e arrays vazios e com `NULL`.

Casos que precisam de teste explícito:

* numeração de parâmetros com CTE + subquery + `LATERAL`;
* `WITH RECURSIVE` sobre uma hierarquia;
* operador JSONB `?` junto com parâmetros;
* `SKIP LOCKED` com duas transações concorrentes;
* `LISTEN`/`NOTIFY` entre duas conexões;
* `COPY` de um volume que não caberia confortavelmente em um único buffer.

---

# 12. Out of Scope

Não implemente:

* PostGIS, pgvector e outras extensões;
* busca full-text além do que couber como funções e operadores comuns (`to_tsvector`, `to_tsquery`, `@@`), que são opcionais;
* `MERGE`;
* particionamento e DDL (pertencem ao Milestone 09);
* protocolo de replicação lógica.

---

# 13. Acceptance Criteria

## Tipos

* [x] UUID, data/hora, numeric, JSON/JSONB, arrays e enums são suportados.
* [x] Cada tipo externo fica atrás de uma feature.
* [x] `sum(bigint)` e `avg` de inteiros estão disponíveis.

## Expressões

* [x] `CASE`, `COALESCE`, `NULLIF`, `NOT`, `BETWEEN` e `EXISTS` são suportados.
* [x] `ANY`/`ALL` com arrays são suportados.
* [x] A aritmética é tipada.
* [x] `CAST` é tipado.

## Composição

* [x] CTEs, `WITH RECURSIVE` e CTEs com mutação são suportadas.
* [x] Operações de conjunto são suportadas.
* [x] Tabelas derivadas e `LATERAL` são suportadas.

## Agregação

* [x] Window functions são suportadas.
* [x] `FILTER` é suportado.
* [x] `count(*)` tem representação semântica.

## JSON

* [x] Os operadores JSONB listados são suportados.
* [x] Chaves e caminhos são parâmetros.

## Locking e Sessão

* [x] As cláusulas de lock são suportadas.
* [x] Combinações inválidas são rejeitadas.
* [x] `COPY` funciona com streams.
* [x] `LISTEN`/`NOTIFY` funciona.
* [x] Advisory locks funcionam e não vazam para o pool.

## Arquitetura

* [x] Nenhuma abstração de dialeto foi introduzida.
* [x] Nenhum sistema de plugins foi introduzido.
* [x] A AST continua sem SQL renderizado.

## Testes e Qualidade

* [x] Os testes exigidos de cada grupo existem e passam.
* [x] `cargo test` passa sem PostgreSQL.
* [x] `cargo test --all-features` passa.
* [x] `cargo fmt --check` passa.
* [x] `cargo clippy --all-targets --all-features -- -D warnings` passa.

---

# 14. Definition of Done

O milestone está completo quando todos os grupos estão implementados e cada um tem pelo menos um teste de integração contra PostgreSQL. Por exemplo:

* uma query com `WITH RECURSIVE` e window function devolvendo linhas tipadas com `uuid` e `timestamptz`;
* uma fila de jobs com `FOR UPDATE SKIP LOCKED` processada por duas conexões concorrentes sem duplicação;
* uma notificação enviada por uma conexão e recebida por outra.

Os seguintes comandos devem passar:

```text
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo test --all-features -- --ignored   (com o ambiente de teste configurado)
```

Não comece o Milestone 09 automaticamente.

---

# 15. Decisões

## Tipos

* **Data/hora com `chrono`** (feature `chrono`, sem features padrão do crate): `NaiveDate`, `NaiveTime`, `NaiveDateTime` (`timestamp`) e `DateTime<Utc>` (`timestamptz`) são tipos distintos, como pede o milestone. `infinity`, `-infinity` e `24:00:00` não cabem nesses tipos e viram `DecodeError`. `time` não foi suportado em paralelo.
* **`interval` é um tipo próprio** (`Interval { months, days, microseconds }`), igual à representação do PostgreSQL: nenhum tipo do `chrono` guarda meses e dias separadamente.
* **`numeric` com `rust_decimal`**: o valor é enviado em binário (base 10000, convertido do texto do `Decimal`) e decodificado com `Decimal::from_str_exact`. `NaN`, infinitos e valores com mais de 28 dígitos significativos viram `DecodeError`, nunca arredondamento. Com a feature, `sum(bigint)`, `sum(numeric)` e `avg` de inteiros e `numeric` produzem `Decimal`.
* **JSON** (feature `serde_json`): `serde_json::Value` e `Json<T>` para qualquer `T: Serialize + DeserializeOwned`. Parâmetros vão como `jsonb`; o PostgreSQL os converte para colunas `json` (cast de atribuição). Resultados `json` e `jsonb` são decodificados. Um valor que o serde não serializa falha ao enviar, com `ProtocolError::InvalidParameter`.
* **Arrays** `Vec<T>` (e `Vec<Option<T>>`) de uma dimensão para os tipos escalares suportados, em binário. Arrays multidimensionais viram `DecodeError`. `Vec<u8>` continua sendo `bytea`; `Vec<Vec<u8>>` é `bytea[]`.
* **Enums** com `#[derive(PgEnum)]` e `#[pg_enum(name = "...")]` obrigatório; rótulo padrão em snake case, `#[pg_enum(rename = "...")]` por variante. O valor é enviado como texto sem tipo declarado, e o PostgreSQL o converte para o enum; a decodificação confere o rótulo, já que o OID de um enum muda por banco. O derive implementa os traits selados por meio de `elephant::__private`, oculto e fora da API pública.

## Expressões e agregação

* **Agregados são `Aggregate<T>`**, distinto de `Expression<T>`: só agregados aceitam `filter` e `over`, e `where_` não aceita agregados (o `having` aceita `Aggregate<bool>`). Como já acontecia com `sum`, o tipo é o não nulo; sobre zero linhas o resultado é NULL e deve ser lido como `Option`.
* **Funções só de janela** (`row_number`, `rank`, `dense_rank`, `lag`, `lead`, `first_value`, `last_value`) são `WindowFunction<T>` e só viram expressão com `over`. `lag`/`lead` são anuláveis. Frames (`ROWS BETWEEN`) não foram implementados; vale o frame padrão.
* `GROUP BY ROLLUP`, `CUBE` e `GROUPING SETS` (opcionais) não foram implementados; ficam disponíveis por SQL bruto.
* `count_all()` é `Expression::CountAll` na AST.
* `NOT` é o operador `!` sobre `Expression<bool>`.
* Aritmética (`add`, `sub`, `mul`, `div`, `rem`) só existe para tipos numéricos (`Numeric`), com os dois lados do mesmo tipo; `concat` e as funções de texto só existem para texto (`Text`).
* `cast::<U>()` usa o tipo PostgreSQL de `U`, sem texto livre.
* `case_when::<T, _>(...)` precisa do tipo quando o valor não o determina. Termina com `otherwise` (tipo `T`) ou `end` (anulável).
* `coalesce(expr, fallback)` recebe dois argumentos, e o fallback é um valor ou uma expressão não anulável, então o resultado é não anulável; para mais argumentos, aninhe chamadas.
* `now()` e `current_date()` existem só com a feature `chrono`, que fornece os tipos Rust.
* Funções novas usam a chamada de função geral da AST. As construções com sintaxe própria têm variante própria: `CASE`, `BETWEEN`, `EXISTS`, subquery escalar, `ANY`/`ALL`, operadores binários, `CAST`, `FILTER`, `OVER` e `CURRENT_DATE`.
* **`= ANY($1)` versus `IN`**: `eq_any` envia a lista inteira como um único parâmetro array, então o SQL não cresce com a lista, um único prepared statement atende listas de qualquer tamanho e não há limite de elementos. `in_` gera um parâmetro por elemento. Está documentado em `eq_any`.

## Composição

* **Colunas de CTEs e tabelas derivadas** são nomeadas explicitamente (`WITH "t" ("a", "b") AS ...`, `AS "d" ("a", "b")`) pelo alias de cada item, ou pelo nome da coluna, ou `column{n}`. Assim os nomes nunca dependem da nomeação implícita do PostgreSQL. Projeções em tupla dão colunas tipadas com `columns()`; projeções de um item, com `column()`.
* `Cte::recursive(nome, base, |cte| passo)` gera `WITH RECURSIVE ... base UNION ALL passo`. CTEs com mutação usam `delete_from/update/insert_into ... returning(...)`.
* **Operações de conjunto** exigem o mesmo tipo de projeção. O operando da direita vai entre parênteses. O PostgreSQL só ordena o resultado combinado por colunas de saída, então o `ORDER BY` é escrito como a posição do item na projeção (`ORDER BY 1 DESC`). Uma ordenação fora da projeção é `CompileError::SetOperationOrderNotProjected`.
* **Tabela derivada** com `SelectQuery::alias` (alias obrigatório), `Derived::lateral()`, e `cross_join` para `CROSS JOIN LATERAL`. `inner_join_using`/`left_join_using` geram `JOIN ... USING`.
* A numeração de parâmetros continua global; o compilador percorre CTEs, subqueries e tabelas derivadas em ordem de escrita.

## JSONB e locking

* Chaves são parâmetros de texto, que o PostgreSQL resolve para o operador `text`; índices são `i32`; caminhos são `text[]`. Em `jsonb_build_object` as chaves recebem `CAST($n AS text)`, porque os argumentos da função são `"any"` e um parâmetro sem tipo não seria resolvido. O operador `?` convive com `$n`, e isso tem teste contra o servidor.
* **Locking**: `for_update`, `for_no_key_update`, `for_share` e `for_key_share` adicionam cláusulas, e `of`, `nowait` e `skip_locked` modificam a última. As combinações inválidas viram `CompileError`: `NOWAIT` junto com `SKIP LOCKED`, modificador sem cláusula, e lock junto com operação de conjunto. `OF` usa o alias da tabela quando ela tem um.

## Sessão

* **COPY** de tabela (com colunas opcionais), em texto ou CSV, com `HEADER` opcional. Usa o protocolo simples, porque `COPY` não aceita parâmetros (`CopyWithParameters`). Os dados são transmitidos em partes:
  * envio: `CopyIn::send` (mensagens de até 64 KiB) ou `send_from` com `AsyncRead`;
  * recebimento: `CopyOut::next_chunk` ou `write_to` com `AsyncWrite`.

  Um `CopyIn` descartado sem `finish` é abortado com `CopyFail` no próximo uso, e um `CopyOut` descartado é drenado. Um `COPY FROM STDIN` enviado por `execute` falha com `57014` em vez de travar. Ficaram de fora o formato binário e `COPY (query)`.
* **LISTEN/NOTIFY**: canais são identificadores entre aspas. `notify` usa `pg_notify($1, $2)`. As notificações recebidas durante outros statements entram numa fila sem limite, devolvida por `next_notification` antes de esperar pelo servidor.
* **Advisory locks**: os de sessão ficam em `Connection`, os de transação em `Transaction` (`advisory_xact_lock`), então o escopo aparece no tipo. A conexão conta os locks de sessão que tomou. Locks tomados por SQL bruto não entram nessa contagem.
* **Limpeza antes de voltar ao pool (correção de comportamento anterior):** até o M07, o `ROLLBACK` de uma transação descartada era adiado para o próximo uso da conexão, então uma conexão ociosa podia segurar locks de linha. Agora uma conexão devolvida com trabalho pendente é limpa numa task antes de ficar ociosa: `ROLLBACK`, depois `UNLISTEN *` se escutou, `pg_advisory_unlock_all()` se tem advisory locks, e drenagem de statement ou `COPY` abandonado. Isso exigiu a feature `rt` do tokio, que não traz crate novo. Sem runtime, a limpeza volta a acontecer no próximo uso.
