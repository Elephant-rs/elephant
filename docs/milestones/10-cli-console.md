# Milestone 10 — CLI & Console

## Status

Complete

## Target Version

`0.1.0`

## Goal

Entregar a ferramenta de linha de comando `elephant` e o Elephant Console, um console interativo para PostgreSQL integrado às capacidades do Elephant.

A CLI e o console consomem a arquitetura do Elephant. Eles orquestram componentes de baixo nível, e nenhum componente de baixo nível depende deles (arquitetura, seções 38, 39 e 47.16).

```text
elephant (CLI)
 │
 ├── migrate       → Migrations (Milestone 09)
 ├── schema        → Introspecção, Diff, geração de código
 └── console       → Executor, Introspecção, Compiler
```

---

# 1. Required Reading

Antes de implementar, siga `AGENTS.md`.

Leia:

1. `docs/architecture.md`, em especial as seções 38, 39, 44 e 47.16
2. `docs/development.md`
3. os milestones 03 a 09

---

# 2. Scope

Este milestone inclui:

* o executável `elephant`, um binário do próprio crate `elephant` atrás da feature `cli`;
* configuração da conexão;
* comandos de migration;
* comandos de schema, incluindo geração de código Rust a partir do banco;
* Elephant Console interativo;
* comandos de inspeção no console.

---

# 3. Crate

A CLI é um alvo binário do crate `elephant` (`src/bin/elephant/`), ligado pela feature `cli`, desligada por padrão (arquitetura, seção 44). Quem usa só a biblioteca não compila nada da CLI.

Regras:

* o binário usa apenas a API pública da biblioteca, como qualquer aplicação; a biblioteca nunca depende dele;
* a CLI não reimplementa lógica que pertence à biblioteca. Se precisar de algo que a biblioteca não expõe, a mudança é feita na biblioteca, na camada responsável;
* instalação via `cargo install elephant --features cli`.

A CLI não adiciona dependências além das que `elephant` já tem (arquitetura, seção 27):

* o parsing de argumentos é próprio, limitado aos subcomandos e opções documentados;
* o console lê linhas da entrada padrão, sem edição avançada de linha. Histórico com setas e autocomplete ficam fora do escopo.

---

# 4. Configuração

A conexão é resolvida nesta ordem:

1. opção `--database-url`;
2. variável de ambiente `DATABASE_URL`;
3. arquivo `elephant.toml` no diretório do projeto, com um subconjunto simples de TOML (`chave = "valor"`) lido pelo próprio Elephant.

Regras:

* a senha nunca é impressa, nem em erros nem no banner do console;
* o diretório de migrations é configurável (padrão: `migrations/`);
* nenhum arquivo `.env` é lido implicitamente sem decisão documentada.

---

# 5. Comandos de Migration

```text
elephant migrate                 aplica as migrations pendentes
elephant migrate status          lista aplicadas, pendentes e divergentes
elephant migrate new <nome>      cria uma migration vazia com a versão atual
elephant migrate revert [N]      reverte as últimas N migrations (padrão: 1)
```

Regras:

* os comandos usam o módulo de migrations do Milestone 09;
* `migrate` mostra cada migration aplicada e sua duração;
* `revert` pede confirmação interativa, a menos que `--yes` seja passado;
* o código de saída é diferente de zero em qualquer falha, para uso em CI.

A sintaxe com espaço (`migrate status`) substitui a forma `migrate:status` citada na arquitetura, por seguir a convenção usual de subcomandos. Atualize a arquitetura se essa decisão for mantida.

---

# 6. Comandos de Schema

```text
elephant schema pull        gera structs Rust derive(Table) a partir do banco
elephant schema diff        mostra o diff entre o schema declarado e o banco
elephant migrate generate   gera uma migration a partir do diff
```

## schema pull

* gera um arquivo Rust por schema ou por tabela (decisão documentada);
* os tipos Rust seguem os mapeamentos dos milestones 06 e 08;
* colunas de tipo sem mapeamento geram um comentário explicando a omissão, sem falha silenciosa;
* o código gerado passa em `cargo fmt` e compila.

## schema diff e migrate generate

* o schema declarado é obtido a partir de metadados exportados pela aplicação. Avalie e documente o mecanismo (por exemplo, um binário ou teste da aplicação que exporta o modelo de schema em JSON, que a CLI lê). A CLI não compila nem carrega o código da aplicação dinamicamente;
* mudanças destrutivas são destacadas na saída.

---

# 7. Elephant Console

```text
$ elephant console

Elephant 0.1.0
Database: app @ localhost
PostgreSQL 18.1

elephant>
```

O console aceita:

* SQL PostgreSQL, executado pelo Executor do Elephant, com o resultado em tabela;
* comandos de inspeção iniciados por `.`.

## Decisão: SQL, não código Rust

A arquitetura imagina o console avaliando expressões do Query Builder (`db.select(...)`). Avaliar Rust interativamente exigiria compilar código a cada entrada ou embutir um interpretador de Rust. As duas opções estão fora de uma implementação simples e mantível.

Neste milestone, o console aceita SQL e comandos de inspeção. A avaliação do Query Builder fica registrada como trabalho futuro, e a arquitetura deve ser atualizada para refletir essa decisão.

## Comandos de inspeção

```text
.tables                  lista tabelas
.describe <tabela>       colunas, tipos, nulidade, defaults e constraints
.indexes <tabela>        índices
.schema [tabela]         DDL gerado pelo Elephant
.explain <sql>           EXPLAIN
.explain_analyze <sql>   EXPLAIN ANALYZE (pede confirmação se o SQL não for SELECT)
.timing on|off           mostra o tempo de execução
.help                    lista os comandos
.quit                    sai
```

Regras:

* os comandos de inspeção usam o módulo de introspecção do Milestone 09;
* comandos SQL de várias linhas terminam com `;`;
* `Ctrl-C` cancela a query em execução (cancelamento do Milestone 07) sem fechar o console;
* erros do PostgreSQL são mostrados com SQLSTATE, mensagem, detail, hint e a posição indicada na query;
* resultados grandes são paginados ou truncados com aviso. Eles nunca são carregados inteiros na memória sem limite.

---

# 8. Saída

* tabelas formatadas para o terminal, com `NULL` visualmente distinto de string vazia;
* opção `--format json` nos comandos que produzem dados, para uso por scripts;
* cores apenas quando a saída é um terminal, respeitando `NO_COLOR`.

---

# 9. Testing Requirements

Sem banco:

* parsing de argumentos de cada comando;
* resolução da configuração na ordem documentada;
* senha ausente em toda a saída;
* parsing dos comandos `.` do console;
* separação de comandos SQL por `;`, respeitando strings e comentários;
* formatação de tabelas, incluindo `NULL`, Unicode e valores longos;
* geração de código do `schema pull` a partir de um modelo de schema fixo (snapshot do código gerado).

Com PostgreSQL (`#[ignore]`):

* `migrate`, `migrate status` e `migrate revert` de ponta a ponta;
* `schema pull` gerando código que compila;
* sessão do console por stdin não interativo: SQL, `.tables`, `.describe` e erro do servidor;
* código de saída diferente de zero em falha.

---

# 10. Out of Scope

Não implemente:

* avaliação de código Rust ou do Query Builder no console;
* interface gráfica ou web;
* gerenciamento de múltiplos ambientes além da configuração da seção 4;
* autocomplete de SQL além de nomes de comandos `.` e de tabelas (opcional).

---

# 11. Acceptance Criteria

## CLI

* [x] A feature `cli` do crate `elephant` instala o executável `elephant`.
* [x] `elephant` não é dependência da biblioteca.
* [x] A configuração segue a ordem documentada.
* [x] A senha nunca é impressa.
* [x] Códigos de saída refletem falhas.

## Migrations e Schema

* [x] `migrate`, `migrate status`, `migrate new` e `migrate revert` funcionam.
* [x] `schema pull` gera código que compila.
* [x] `schema diff` e `migrate generate` funcionam com o mecanismo de exportação documentado.

## Console

* [x] O console executa SQL e mostra resultados em tabela.
* [x] Os comandos de inspeção listados funcionam.
* [x] `Ctrl-C` cancela a query sem fechar o console.
* [x] Erros do PostgreSQL são mostrados com todos os campos úteis.
* [x] Resultados grandes não esgotam a memória.

## Arquitetura

* [x] A CLI não reimplementa lógica da biblioteca.
* [x] A decisão sobre o console aceitar SQL está refletida na arquitetura.

## Testes e Qualidade

* [x] Os testes exigidos existem e passam.
* [x] Cada dependência foi avaliada e justificada.
* [x] `cargo test` passa no workspace sem PostgreSQL.
* [x] `cargo fmt --check` passa.
* [x] `cargo clippy --all-targets --all-features -- -D warnings` passa.

---

# 12. Definition of Done

O milestone está completo quando, contra um PostgreSQL real, um usuário consegue:

1. instalar a CLI (`cargo install elephant --features cli`);
2. puxar o schema de um banco existente para structs Rust que compilam;
3. criar, aplicar, listar e reverter migrations;
4. abrir o console, listar e descrever tabelas, executar SQL e cancelar uma query longa com `Ctrl-C`.

Os seguintes comandos devem passar no workspace:

```text
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo test --all-features -- --ignored   (com o ambiente de teste configurado)
```

Com este milestone, o roadmap inicial do Elephant está completo.

---

# 13. Decisões

## Crate e dependências

* **Um crate só.** A CLI foi escrita primeiro como o crate `elephant-cli` e depois unificada no `elephant`: um binário (`src/bin/elephant/`) com `required-features = ["cli"]`. O usuário escolhe o que quer pelas features, como no resto da biblioteca, e há um nome só para instalar e publicar. `elephant-macros` continua separado porque o Rust exige que macros procedurais sejam um crate próprio.
* **Dependências:** a feature `cli` liga `migrate` (que liga `introspection`), `tls` (para bancos que exigem TLS) e a feature `signal` do `tokio`.
  * `signal` é a única novidade. Ela traz o crate `signal-hook-registry` (do próprio ecossistema tokio) para tratar Ctrl-C sem encerrar o processo. A biblioteca padrão não tem API de sinais, e fazer isso à mão exigiria FFI `unsafe` por plataforma.
  * `tokio::select!` (feature `macros`) não é usado; a corrida entre query e Ctrl-C é um `poll_fn`.
  * O parsing de argumentos, o subconjunto de TOML, a formatação de tabelas e a saída JSON são código próprio.
  * O teste `cli_generated` compila o código gerado no snapshot do `schema pull` e por isso exige as features de tipos (`uuid`, `chrono`, `rust_decimal`, `serde_json`).

## O que a biblioteca ganhou

A CLI não reimplementa nada da biblioteca. O que lhe faltava foi adicionado na camada responsável:

* **`Connection::query_text(sql, max_rows)`** (camada client). Executa SQL ad hoc com resultados em formato texto, para exibir qualquer tipo (`point`, `inet` etc.), sem cache de statements. O `Execute` leva limite de linhas, e o servidor responde `PortalSuspended` (nova mensagem do protocolo), então as linhas além do limite nunca são enviadas. Retorna `TextResult`, com colunas, linhas, command tag e se foi truncado.
* **`migration::split_statements`**: o divisor de statements das migrations, agora público e com o resto incompleto do texto, usado pelo console para juntar linhas até o `;`.
* **`impl Display for ConnectOptions`**: o alvo da conexão como URL, sem senha e sem parâmetros. É o que o banner e as mensagens mostram.
* **`DatabaseSchema::to_json` / `from_json`** (feature `introspection`): o modelo de schema em JSON próprio (`"format": 1`), escrito e lido sem dependência, com inteiros exatos.

## Configuração

* Ordem: `--database-url`, depois `DATABASE_URL` (ignorada se vazia), depois `elephant.toml` no diretório atual.
* O arquivo aceita só linhas `chave = "valor"`, comentários `#` e linhas vazias. As chaves são `database_url`, `migrations`, `migrations_table`, `declared_schema` e `schemas` (separados por vírgula). Uma chave desconhecida é erro.
* `migrations_table` expõe o nome configurável da tabela de controle (Milestone 09).
* **Nenhum `.env` é lido:** carregar um arquivo implicitamente pode conectar a um banco inesperado. Quem usa `.env` exporta as variáveis.
* **Senha:** a URL nunca é impressa; só o `Display` sem senha. Erros de argumentos e de configuração citam a opção ou a linha, nunca o valor. Os testes de ponta a ponta verificam que `:senha@` não aparece em nenhuma saída.

## Comandos

* Subcomandos com espaço (`migrate status`), registrados na arquitetura. Opções podem vir antes ou depois dos subcomandos, como `--opção valor` ou `--opção=valor`. Uma opção que não se aplica ao comando é erro, não é ignorada.
* **Códigos de saída:** 0 em sucesso, 2 para erro de uso, 1 para qualquer outra falha (conexão, migration, statements do console vindos de stdin não interativo).
* `migrate new` cria `up.sql` e `down.sql` só com comentários. Apagar o `down.sql` torna a migration irreversível.
* `migrate revert` lista o que vai reverter e pede confirmação em stderr, lendo a resposta de stdin; só `y`/`yes` confirma. `--yes` pula a pergunta.
* `migrate` mostra cada migration aplicada com a duração e avisa sobre migrations aplicadas cujos arquivos sumiram.
* `--format json` vale para `migrate`, `migrate status`, `schema diff`, `schema pull` (o modelo de schema em JSON) e os resultados SQL do console.
* **Cores:** só quando a saída é um terminal e `NO_COLOR` não está definido.

## Schema

* **Schema declarado:** a aplicação exporta o modelo com `DatabaseSchema::declared([...]).to_json()`, por exemplo num teste ou num binário pequeno, e grava um arquivo. A CLI lê esse arquivo (`--declared` ou `declared_schema`). Ela nunca compila nem carrega código da aplicação.
* `schema diff` e `migrate generate` introspectam os schemas configurados e os usados pelas tabelas declaradas. Mudanças destrutivas são marcadas: `-- DESTRUCTIVE` em vermelho, ou `"destructive": true` em JSON.
* **`schema pull`:**
  * **Um arquivo por schema** (`<schema>.rs` com `--output`, ou stdout), com seus enums (`PgEnum`) e tabelas: uma struct por tabela, nomeada em `UpperCamelCase`.
  * O cabeçalho diz quais features do `elephant` o código usa.
  * Tipos seguem os mapeamentos dos milestones 06 e 08. Quando o tipo declarado difere do real (`varchar(255)` declarado como `text`, `numeric(12,2)`, `GENERATED ALWAYS`), um comentário mostra o tipo real.
  * Colunas sem mapeamento (`point`) e colunas geradas, que não podem ser inseridas, ficam de fora com um comentário.
  * Checks, índices e constraints de várias colunas aparecem num comentário: o derive não os descreve, e migrations geradas a partir dele os preservam.
  * Nomes que não são identificadores Rust usam `#[column(name = ...)]`; palavras-chave usam `r#`.
  * O snapshot do código gerado é compilado por `tests/generated.rs` e verificado com `rustfmt --check`.

## Console

* Aceita SQL e comandos `.`, não Rust (decisão registrada na arquitetura). Entrada por linhas de stdin, sem edição, histórico nem autocomplete. O prompt só aparece quando stdin é um terminal.
* **Statements:** um comando `.` ocupa uma linha inteira. SQL é acumulado até um `;` fora de strings, comentários e dollar quotes, e cada statement roda separadamente.
* **Limite de linhas:** cada statement traz no máximo 1000 linhas; além disso aparece um aviso. Células são cortadas em 100 colunas de terminal com `…`, e quebras de linha aparecem como `\n`. `NULL` aparece como `NULL` (esmaecido no terminal), distinto da string vazia. A largura considera caracteres largos do leste asiático e marcas combinantes.
* **Ctrl-C:** durante um statement, envia o cancelamento do Milestone 07 numa task, e o statement termina com SQLSTATE 57014. Enquanto se digita, Ctrl-C descarta o statement em andamento. O console continua aberto nos dois casos.
* **Erros:** severidade, mensagem, SQLSTATE, a linha do statement com `^` na posição, DETAIL, HINT e schema, tabela, coluna e constraint quando presentes.
* `.explain` e `.explain_analyze` mostram o plano em linhas, sem tabela. `.explain_analyze` pede confirmação quando o statement não começa com `SELECT`, `VALUES` ou `TABLE`; `WITH` também pede, porque pode modificar dados.
* `.schema` mostra o DDL que o Elephant geraria a partir do modelo introspectado.
