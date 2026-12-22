# Milestone 09 — Introspection & Migrations

## Status

Complete, except for testing older PostgreSQL versions (see section 15)

## Target Version

`0.0.10`

## Goal

Dar ao Elephant a capacidade de ler o schema real de um banco PostgreSQL, compará-lo com o schema declarado em Rust e gerenciar a evolução desse schema com migrations versionadas.

Conceitualmente (arquitetura, seção 37):

```text
Schema declarado (derive(Table))
        │
        ├────────────────────┐
        ▼                    ▼
Metadados de Schema    Introspecção PostgreSQL
        │                    │
        └─────────┬──────────┘
                  ▼
             Diff de Schema
                  │
                  ▼
              Migration
```

Introspecção e migrations são ferramentas. Uma aplicação não precisa delas para executar queries.

---

# 1. Required Reading

Antes de implementar, siga `AGENTS.md`.

Leia:

1. `docs/architecture.md`, em especial as seções 36, 37, 43 e 47.16
2. `docs/development.md`
3. os milestones 03 a 08
4. a documentação do PostgreSQL sobre `pg_catalog` e `information_schema`

---

# 2. Scope

Este milestone inclui:

* modelo de dados do schema introspectado;
* introspecção via `pg_catalog`;
* geração de DDL a partir do modelo;
* diff entre schema declarado e schema introspectado;
* migrations versionadas em arquivos SQL;
* execução de migrations com controle de versão, checksum e lock;
* status e reversão de migrations;
* geração de migration a partir do diff.

---

# 3. Organização

Introspecção e migrations são módulos separados, atrás de features opcionais:

```text
src/introspection/   feature "introspection"
src/migration/       feature "migrate" (depende de "introspection" apenas onde o diff exigir)
```

Regras:

* o núcleo de queries não depende desses módulos;
* esses módulos usam o Executor e o SQL bruto do Elephant para consultar o catálogo;
* se o tamanho justificar, avalie mover esses módulos para um crate próprio (arquitetura, seção 44) e documente a decisão.

---

# 4. Modelo de Schema

Defina um modelo de dados próprio do schema, independente da forma como ele foi obtido:

```text
Schema
├── tabelas
│   ├── colunas (nome, tipo, nulidade, default, identidade, gerada)
│   ├── chave primária
│   ├── chaves estrangeiras (colunas, referência, ON DELETE, ON UPDATE)
│   ├── constraints unique
│   ├── constraints check
│   └── índices (colunas ou expressões, unique, método, predicado parcial)
├── enums
├── sequences
└── extensões
```

O mesmo modelo é produzido por:

* introspecção de um banco real;
* metadados de structs `derive(Table)` (Milestone 06).

Os dois caminhos convergem nesse modelo, e o diff compara dois valores dele.

---

# 5. Introspecção

Consulte `pg_catalog` (preferido, por ser completo e eficiente) e use `information_schema` apenas quando trouxer vantagem clara.

Regras:

* a introspecção é limitada aos schemas pedidos (padrão: `public`);
* objetos de sistema (`pg_catalog`, `information_schema`, `pg_toast`) são excluídos;
* tipos são normalizados (por exemplo, `int4` → `integer`, `varchar(255)` com o tamanho preservado);
* defaults são preservados como expressões SQL do servidor (`pg_get_expr`). Eles são `RawSql` vindo do banco, nunca reinterpretados como valores;
* as versões suportadas do PostgreSQL são declaradas (no mínimo as versões com suporte oficial no momento da implementação) e testadas.

---

# 6. Geração de DDL

Gere DDL PostgreSQL a partir do modelo:

```text
CREATE TABLE, DROP TABLE
ALTER TABLE ADD/DROP/ALTER COLUMN
ADD/DROP CONSTRAINT
CREATE/DROP INDEX
CREATE TYPE ... AS ENUM, ALTER TYPE ... ADD VALUE
```

Regras:

* identificadores sempre com escape;
* a ordem das instruções respeita dependências (tabelas antes de chaves estrangeiras, por exemplo);
* a geração é determinística.

Avalie se a geração de DDL pertence ao compilador PostgreSQL existente ou a um módulo próprio. DDL não é uma query do Query Builder, e a decisão deve preservar as responsabilidades do compilador.

---

# 7. Diff de Schema

O diff compara dois modelos e produz uma lista ordenada de mudanças.

Regras:

* o diff é uma função pura e testável sem banco;
* mudanças destrutivas (remover tabela ou coluna, estreitar tipo, adicionar `NOT NULL` sem default) são marcadas como destrutivas;
* renomeações não são inferidas automaticamente: o diff mostra remoção + adição e documenta que renomear exige edição manual;
* o diff nunca é aplicado automaticamente ao banco.

---

# 8. Migrations

Formato em arquivos:

```text
migrations/
├── 20261220120000_create_users/
│   ├── up.sql
│   └── down.sql
└── 20261221090000_add_users_email_index/
    └── up.sql
```

Regras:

* a versão é o prefixo numérico e define a ordem;
* `down.sql` é opcional; sem ele, a migration é irreversível;
* migrations são SQL escrito ou revisado por pessoas. O Elephant não executa código Rust arbitrário como migration neste milestone.

---

# 9. Execução de Migrations

O executor de migrations:

* cria a tabela de controle (`elephant_migrations` ou nome configurável) se ela não existir;
* registra versão, nome, checksum, data de aplicação e duração;
* aplica migrations pendentes em ordem, cada uma em sua própria transação;
* permite marcar uma migration para executar fora de transação (necessário para `CREATE INDEX CONCURRENTLY`), com um marcador documentado no arquivo;
* usa um advisory lock para impedir execuções concorrentes;
* detecta uma migration já aplicada cujo arquivo mudou (checksum diferente) e falha com erro claro;
* detecta migrations aplicadas no banco que não existem mais nos arquivos e informa;
* reverte as últimas N migrations usando `down.sql`.

Erros usam um tipo próprio (`MigrationError`), preservando o `DatabaseError` de origem e o nome do arquivo.

Migrations podem ser embutidas no binário da aplicação (por exemplo, com uma macro `embed_migrations!` em `elephant-macros`) para aplicação na inicialização. Avalie e documente.

---

# 10. Geração de Migration

Gere uma nova migration a partir do diff entre o schema declarado e o banco:

* o `up.sql` contém o DDL das mudanças;
* o `down.sql` contém o DDL inverso quando ele existir sem perda de dados. Caso contrário, contém um comentário explicando por que a reversão não foi gerada;
* mudanças destrutivas geram um comentário de aviso no arquivo;
* o arquivo é gerado para revisão humana e nunca aplicado automaticamente.

---

# 11. Testing Requirements

Sem banco:

* diff entre modelos para cada tipo de mudança;
* marcação de mudanças destrutivas;
* geração de DDL e ordem de dependências;
* leitura e ordenação dos arquivos de migration;
* cálculo de checksum;
* conversão de `derive(Table)` para o modelo de schema.

Com PostgreSQL (`#[ignore]`):

* introspecção de um schema criado pelo teste com todos os tipos de objeto da seção 4;
* round-trip: DDL gerado a partir do modelo, aplicado, introspectado e comparado sem diferenças;
* aplicação de migrations pendentes;
* falha no meio de uma migration desfaz apenas aquela migration;
* migration fora de transação;
* duas execuções concorrentes: apenas uma aplica, a outra espera ou falha de forma clara;
* checksum alterado gera erro;
* reversão com `down.sql` e recusa sem `down.sql`.

---

# 12. Out of Scope

Não implemente:

* a CLI (Milestone 10);
* migrations em Rust (código arbitrário);
* inferência automática de renomeações;
* aplicação automática de diffs;
* migração de dados;
* views, materialized views, triggers, funções e políticas de RLS na introspecção (podem ser documentados como limitação).

---

# 13. Acceptance Criteria

## Introspecção

* [x] O modelo de schema cobre os objetos da seção 4.
* [x] A introspecção usa `pg_catalog` e exclui objetos de sistema.
* [x] Defaults são preservados como SQL do servidor.
* [ ] As versões suportadas do PostgreSQL estão declaradas e testadas. (Declaradas: 15 a 18. Testada só a 18, a única disponível no ambiente de desenvolvimento.)

## Diff e DDL

* [x] `derive(Table)` e a introspecção produzem o mesmo modelo.
* [x] O diff é puro e determinístico.
* [x] Mudanças destrutivas são marcadas.
* [x] O DDL respeita dependências e escapa identificadores.
* [x] O round-trip modelo → DDL → banco → modelo não gera diferenças.

## Migrations

* [x] O formato de arquivos está documentado.
* [x] A tabela de controle registra versão, checksum e data.
* [x] Cada migration roda em transação, com opção documentada para rodar fora dela.
* [x] Execuções concorrentes são impedidas por advisory lock.
* [x] Checksums alterados são detectados.
* [x] A reversão funciona com `down.sql`.
* [x] A geração de migration produz arquivos para revisão.

## Arquitetura

* [x] O núcleo de queries não depende de introspecção nem de migrations.
* [x] Os módulos ficam atrás de features opcionais.
* [x] Nenhum diff é aplicado automaticamente.

## Testes e Qualidade

* [x] Os testes exigidos existem e passam.
* [x] `cargo test` passa sem PostgreSQL.
* [x] `cargo fmt --check` passa.
* [x] `cargo clippy --all-targets --all-features -- -D warnings` passa.

---

# 14. Definition of Done

O milestone está completo quando, contra um PostgreSQL real:

1. uma struct `derive(Table)` nova gera uma migration `CREATE TABLE` revisável;
2. a migration é aplicada e registrada na tabela de controle;
3. a introspecção do banco não mostra diferença em relação à struct;
4. um campo adicionado à struct gera uma migration `ALTER TABLE ... ADD COLUMN`;
5. a última migration é revertida com `down.sql`.

Os seguintes comandos devem passar:

```text
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo test --all-features -- --ignored   (com o ambiente de teste configurado)
```

Não comece o Milestone 10 automaticamente.

---

# 15. Decisões

## Organização

* `src/introspection/` (feature `introspection`) contém o modelo (`model.rs`), a leitura do catálogo (`catalog.rs`), a conversão de `derive(Table)` (`declared.rs`), o diff (`diff.rs`) e o DDL (`ddl.rs`). `src/migration/` (feature `migrate`, que liga `introspection`) contém arquivos, execução, divisão de scripts e geração.
* **Nenhum crate novo e nenhuma dependência nova.** Os módulos usam o protocolo simples e o escape de identificadores internos ao Elephant. Um crate separado só exporia uma API pública a mais para manter estável (arquitetura, seção 44). O SHA-256 dos checksums é o de `src/crypto/`.
* **O DDL não fica no compilador de queries.** Ele é gerado a partir do modelo de schema, não da AST, e não tem parâmetros. Reutiliza apenas o escape de identificadores do compilador.
* O núcleo ganhou apenas `Connection::execute_script` (`pub(crate)`, compilado só com `migrate`), que envia um script de vários statements pelo protocolo simples.

## Modelo e introspecção

* O texto de tipos vem de `format_type` (`integer`, `character varying(255)`, `timestamp with time zone`, `text[]`). Defaults, expressões geradas, checks, chaves e predicados de índice vêm de `pg_get_expr` e `pg_get_indexdef`, que também escrevem SQL. Tudo é guardado como texto e nunca interpretado. Em consequência, um modelo escrito à mão ou declarado precisa usar a forma impressa pelo servidor (`'active'::text`, `(price > 0)`), e o PostgreSQL reescreve expressões quando o tipo de uma coluna muda.
* Só `pg_catalog`, sem `information_schema`. Só os schemas pedidos (padrão `public`); `pg_catalog`, `information_schema` e `pg_toast*` são ignorados mesmo se pedidos. Objetos de extensões (`pg_depend` com `deptype = 'e'`) ficam de fora, porque a extensão os cria.
* Partições ficam de fora: pertencem à tabela particionada. Constraints herdadas são lidas na tabela que as define. Sequences de `serial` e de identity pertencem às colunas e não aparecem como sequences. Uma coluna `serial` aparece com o default `nextval(...)`.
* Os índices de chaves primárias, de constraints unique e de exclusion não aparecem como índices. Ordem `DESC`, operator classes, `INCLUDE` e constraints de exclusão não são modelados.
* **Versões:** `MINIMUM_SERVER_VERSION` é 15, a mais antiga com suporte oficial do projeto PostgreSQL em dezembro de 2026 (a 14 saiu de suporte em novembro de 2026). Um servidor mais antigo gera `IntrospectionError::UnsupportedServerVersion`. As consultas usam só colunas do catálogo presentes do 15 ao 18, mas apenas o 18 foi testado. Colunas `VIRTUAL` só existem no 18. **Testar 15, 16 e 17 fica pendente.**
* As consultas rodam uma após a outra. Para um snapshot consistente durante mudanças de schema, rode-as numa transação `REPEATABLE READ`.

## Declarado versus introspectado

* `TableDefinition::declared::<T>()` converte os metadados do derive. Para que o derive descreva o mesmo que a introspecção, `#[column]` ganhou três atributos:
  * `identity`: `GENERATED BY DEFAULT AS IDENTITY`;
  * `unique`: constraint unique de uma coluna;
  * `default = "sql"`: a expressão do default, só para DDL; não é avaliada nem usada como valor.

  `#[column(default)]` sem SQL vira `ColumnDefault::Unspecified`, que corresponde a qualquer default. Na geração de migration ele recebe um comentário, porque não há SQL para escrever.
* Os tipos declarados usam o texto de `format_type`. Um enum declarado é comparado pelo nome sem schema, como `format_type` o imprime quando o schema está no `search_path`.
* **Cobertura (`Coverage`):** cada modelo diz, por tipo de objeto, se lista todos os objetos daquele tipo. A introspecção lista tudo. O modelo declarado é parcial: não conhece índices, checks, enums, sequences nem extensões, nem tabelas fora das structs. O diff:
  * só adiciona um objeto quando o modelo atual é completo para aquele tipo;
  * só remove quando o modelo desejado é completo para aquele tipo.

  Assim, gerar uma migration a partir das structs nunca remove o que elas não mencionam. Colunas e chave primária de uma tabela listada são sempre completas. Uma FK declarada (sem ações referenciais) corresponde a uma FK do banco com quaisquer ações.
* Nomes de constraint ausentes (`None`) correspondem a qualquer nome. Na geração de migration, recebem explicitamente o nome que o PostgreSQL escolheria (`users_pkey`, `users_email_key`, `posts_user_id_fkey`, `users_check`), limitado a 63 bytes, para que o `down.sql` possa removê-las por nome.

## Diff e DDL

* `diff(current, desired)` é uma função pura. As mudanças seguem uma ordem de fases fixa, com ordenação estável sobre a ordem dos modelos, que são ordenados por nome:
  1. extensões, enums e sequences;
  2. remoção de FKs, depois de índices, constraints, tabelas e colunas;
  3. criação de tabelas e colunas;
  4. alterações de coluna;
  5. adição de constraints e índices, depois de FKs;
  6. remoção de sequences, enums e extensões.

  Uma tabela nova é criada sem FKs e sem índices, que viram mudanças separadas, adicionadas depois de todas as tabelas.
* **Destrutivo** (`Change::is_destructive`):
  * remover tabela, coluna, sequence ou enum;
  * mudança de tipo que não seja um alargamento conhecido (`smallint → integer → bigint`, `real → double precision`, `varchar(n)` para tamanho maior ou `text`);
  * `SET NOT NULL`;
  * coluna `NOT NULL` adicionada sem default, identity ou expressão gerada;
  * labels de enum removidos ou reordenados.
* Renomeações não são inferidas: aparecem como remoção mais adição.
* Uma coluna que ganha ou perde expressão gerada é recriada (remoção mais adição), porque o PostgreSQL não altera isso no lugar.
* Labels de enum só podem ser adicionados (`ADD VALUE ... BEFORE`). Remover ou reordenar é `ChangeEnumLabels`, que não tem DDL (`DdlError::EnumLabelsChanged`). Remover uma constraint sem nome também não tem (`DdlError::UnnamedConstraint`).
* Identificadores sempre entre aspas. Labels de enum são constantes de string com aspas duplicadas, porque DDL não aceita parâmetros. Isso é exato com `standard_conforming_strings`, ligado por padrão.

## Migrations

* **Formato:** diretórios `<versão>_<nome>/up.sql` mais `down.sql` opcional. A versão é um `i64`, e o padrão sugerido e gerado é `YYYYMMDDHHMMSS` em UTC. Arquivos soltos e entradas ocultas no diretório são ignorados. Versões repetidas são erro.
* **Checksum:** SHA-256 em hexadecimal do `up.sql`, incluindo os finais de linha. Alterar o `down.sql` não invalida uma migration aplicada.
* **Tabela de controle:** `elephant_migrations`, configurável com `Migrator::table`, com version, name, checksum, applied_at e duration_ms. É criada com `CREATE TABLE IF NOT EXISTS` depois que o lock é obtido, então execuções concorrentes não disputam a criação.
* **Lock:** advisory lock de sessão com chave derivada do nome da tabela de controle (os primeiros 8 bytes de um SHA-256). Uma segunda execução espera e depois não encontra nada pendente. Os testes verificam que só uma aplica. O lock é liberado também em caso de erro.
* **Transação:** cada script roda numa transação própria, junto com o seu registro na tabela de controle. Uma falha desfaz só aquela migration; as anteriores continuam aplicadas.
* **Fora de transação:** um script cuja primeira linha é `-- elephant:no-transaction` é enviado um statement por vez, porque um script enviado inteiro vira uma transação implícita, onde o PostgreSQL recusa `CREATE INDEX CONCURRENTLY`. A divisão em statements respeita strings (inclusive `E'...'`), identificadores entre aspas, dollar quotes e comentários aninhados. Uma falha nesse modo informa que statements anteriores podem ter sido aplicados.
* Migrations aplicadas e ainda pendentes rodam em ordem de versão, inclusive uma versão menor que a última aplicada. Uma migration aplicada cujos arquivos sumiram é informada (`RunReport::missing`, `MigrationStatus::missing`), não revertida.
* **Reversão:** `revert(n)` valida antes de executar que as `n` últimas têm arquivos, checksum inalterado e `down.sql`. Sem isso, falha sem reverter nada (`Irreversible`, `MissingMigration`, `ChecksumMismatch`).
* **Erros:** `MigrationError::Script` guarda o nome do script (`20261220120000_create_users/up.sql`), se ele rodou em transação, e o `Error` de origem, com o `DatabaseError` completo.
* **Embutir:** `embed_migrations!("migrations")` (macro procedural em `elephant-macros`, com a feature `derive`) aplica em tempo de compilação as mesmas regras de nome e lê os scripts com `include_str!`. Editar um script recompila; adicionar um diretório novo só recompila com `cargo:rerun-if-changed=migrations` num build script, o que está documentado.
* As migrations são só SQL; o Elephant não executa código Rust como migration.

## Geração

* `draft(current, desired)` devolve `None` quando não há diferença. Senão, devolve o `up.sql`, com um cabeçalho de revisão, um aviso antes de cada mudança destrutiva e notas para defaults desconhecidos e mudanças de tipo (`USING`). Devolve também o `down.sql`, que é o DDL do diff inverso.
* **Sem `down.sql`:** quando o `up.sql` perde dados, o `down.sql` traz só um comentário explicando por quê. Perdem dados:
  * remover tabela, coluna, sequence ou enum;
  * estreitar um tipo;
  * mudar labels de enum.

  Mudanças que só podem falhar, como `SET NOT NULL`, mantêm a reversão.
* `write_draft` cria o diretório e nunca sobrescreve um existente. `version_now()` lê o relógio, um efeito colateral isolado na geração.
