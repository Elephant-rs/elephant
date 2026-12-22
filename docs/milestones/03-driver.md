# Milestone 03 — Driver

## Status

Complete

## Target Version

`0.0.4`

## Goal

Implementar a base do driver PostgreSQL do Elephant: uma conexão única, correta e testável, que envia um `CompiledQuery` a um servidor real e devolve linhas.

Este é o primeiro milestone com I/O. Ele constrói, de baixo para cima, as camadas de execução da arquitetura:

```text
CompiledQuery
     ↓
Client (Connection)
     ↓
Protocol
     ↓
Transport (TCP)
     ↓
PostgreSQL
     ↓
Protocol
     ↓
Row + Decoder
```

O driver não depende do Query Builder, do Schema nem da AST. Ele recebe SQL e parâmetros. Por isso pode ser implementado antes de Mutations e Typed Schema, e permite que todos os milestones seguintes sejam testados contra um PostgreSQL real.

Ao final deste milestone, o usuário deve conseguir:

```rust
let mut conn = Connection::connect("postgres://app:secret@localhost:5432/app").await?;

let query = db
    .select((&users.id, &users.name))
    .from(users.table.clone())
    .where_(users.active.eq(true))
    .to_sql()?;

let rows = conn.query(&query).await?;
let name: String = rows[0].get(1)?;
```

Resultados tipados a partir da projeção (`Vec<(i32, String)>`), pool e transações pertencem ao Milestone 04.

---

# 1. Required Reading

Antes de implementar, siga `AGENTS.md`.

Leia:

1. `docs/architecture.md`, em especial as seções 16, 21 a 27, 30, 41 e 47
2. `docs/development.md`
3. os milestones 01 e 02
4. a documentação oficial do protocolo do PostgreSQL (capítulo "Frontend/Backend Protocol")
5. RFC 5802 e RFC 7677 (SCRAM-SHA-256)

---

# 2. Scope

Este milestone inclui:

* transporte TCP assíncrono;
* camada de protocolo PostgreSQL (protocolo 3.0);
* startup e autenticação: trust, cleartext, MD5 e SCRAM-SHA-256;
* parsing de connection string e builder de opções;
* uma conexão (`Connection`) usando o extended query protocol;
* codificação de parâmetros;
* `Row` e decodificação dos tipos básicos;
* escape hatch de SQL bruto com bindings;
* erros estruturados por camada;
* infraestrutura de testes de integração contra PostgreSQL real.

---

# 3. Dependências

Este milestone exige as primeiras dependências de runtime. Cada uma precisa ser avaliada conforme `docs/development.md` e justificada no relatório final.

Dependências permitidas:

```text
tokio      runtime assíncrono, TCP e I/O (features mínimas: net, io-util)
getrandom  nonce do cliente SCRAM, a partir do gerador do sistema operacional
```

Regras:

* use o conjunto mínimo de features de cada crate;
* não adicione crates que implementem o protocolo PostgreSQL (`tokio-postgres`, `postgres-protocol`, `sqlx`). O protocolo é responsabilidade do Elephant (arquitetura, seção 27);
* SHA-256, HMAC-SHA-256 e MD5 são implementados pelo Elephant em `src/crypto/`, validados com os vetores oficiais (FIPS 180-4, RFC 4231, RFC 1321), para manter a árvore de dependências mínima (arquitetura, seção 27);
* codificações simples e bem especificadas, como Base64 e percent-encoding, também são implementadas internamente e testadas;
* `tokio` com `macros` e `rt` entra apenas como dev-dependency, para os testes.

O uso direto do `tokio` fica concentrado no transporte e nos tipos públicos assíncronos.

---

# 4. Organização de Módulos

Crie os módulos conforme as responsabilidades da arquitetura (seção 43):

```text
src/
├── transport/   TCP
├── protocol/    mensagens e framing
├── client/      configuração, autenticação e Connection
└── decode/      Row e conversão de valores
```

Não crie `pool/` nem módulos de execução tipada. Eles pertencem ao Milestone 04.

---

# 5. Transport

Responsabilidades:

* abrir a conexão TCP;
* ler e escrever bytes com buffer;
* fechar a conexão.

O transporte não conhece SQL, AST, Query Builder nem mensagens do protocolo.

TLS fica para o Milestone 07. Não crie agora uma abstração de transporte para um TLS que ainda não existe. Ela será introduzida quando houver duas implementações concretas.

---

# 6. Protocol

Responsabilidades:

* codificar mensagens de frontend;
* decodificar mensagens de backend;
* framing (tipo de mensagem e tamanho);
* representar `ErrorResponse` e `NoticeResponse` com todos os campos;
* representar `RowDescription` e `DataRow`;
* representar o estado de transação de `ReadyForQuery`.

Regras:

* o protocolo não depende de Query Builder, Schema, AST ou modelos de aplicação (arquitetura, seção 25);
* codificação e decodificação são funções puras sobre bytes, testáveis sem rede;
* mensagens malformadas ou truncadas viram `ProtocolError`, nunca `panic!`;
* tamanhos declarados pelo servidor são validados antes de alocar memória, com um limite máximo documentado por mensagem.

Mensagens mínimas:

```text
Frontend: StartupMessage, PasswordMessage, SASLInitialResponse, SASLResponse,
          Parse, Bind, Describe, Execute, Sync, Terminate
Backend:  Authentication*, ParameterStatus, BackendKeyData, ReadyForQuery,
          ParseComplete, BindComplete, ParameterDescription, RowDescription,
          NoData, DataRow, CommandComplete, EmptyQueryResponse,
          ErrorResponse, NoticeResponse, NotificationResponse
```

`NotificationResponse` é apenas decodificada e ignorada pela conexão neste milestone. `LISTEN`/`NOTIFY` pertence ao Milestone 08.

---

# 7. Connection String e Opções

Suporte o formato URI do PostgreSQL:

```text
postgres://usuario:senha@host:porta/banco?application_name=app
postgresql://...
```

Regras:

* implemente um parser próprio para o subconjunto suportado e documente esse subconjunto;
* porta padrão `5432`; banco padrão igual ao usuário, como na libpq;
* usuário e senha em percent-encoding são decodificados;
* parâmetros de query desconhecidos geram erro explícito, em vez de serem ignorados;
* `sslmode=disable` é aceito; qualquer outro `sslmode` gera um erro explícito informando que TLS ainda não é suportado. Nunca conecte sem TLS quando o usuário pediu TLS;
* a senha nunca aparece em `Debug`, `Display` ou mensagens de erro.

Ofereça também um builder (`ConnectOptions`) para quem não usa URI.

Unix domain sockets ficam fora deste milestone.

---

# 8. Startup e Autenticação

A mensagem de startup envia `user`, `database`, `application_name` (quando informado) e `client_encoding=UTF8`. O Elephant decodifica texto como UTF-8, então a codificação da sessão precisa ser fixada.

Suporte:

* `AuthenticationOk` (trust);
* `AuthenticationCleartextPassword`;
* `AuthenticationMD5Password`;
* `AuthenticationSASL` com `SCRAM-SHA-256`.

Regras:

* SCRAM verifica a assinatura do servidor (`v=`). Uma assinatura inválida é erro de conexão;
* o nonce do servidor precisa começar com o nonce do cliente;
* `SCRAM-SHA-256-PLUS` (channel binding) fica para o Milestone 07, junto com TLS;
* métodos não suportados (GSS, SSPI, Kerberos) geram erro explícito com o nome do método;
* a normalização SASLprep de senhas não é implementada. Senhas são usadas como bytes UTF-8. Documente a limitação para senhas com caracteres que o SASLprep alteraria;
* `ParameterStatus` e `BackendKeyData` são guardados no estado da conexão;
* um `ErrorResponse` durante o startup (por exemplo, senha errada, SQLSTATE `28P01`) vira `DatabaseError`.

---

# 9. Connection

`Connection` gerencia uma sessão PostgreSQL:

```rust
let mut conn = Connection::connect(url).await?;
let rows: Vec<Row> = conn.query(&compiled).await?;
let affected: u64 = conn.execute(&compiled).await?;
conn.close().await?;
```

Regras:

* `query` e `execute` recebem `&CompiledQuery`. A conexão não conhece o Query Builder (arquitetura, seção 24);
* cada execução usa o extended query protocol com statement e portal sem nome: `Parse`, `Bind`, `Describe`, `Execute`, `Sync`, enviados juntos;
* a conexão lê as respostas até `ReadyForQuery`;
* depois de um `ErrorResponse`, a conexão continua utilizável;
* se um future de execução for descartado no meio da troca de mensagens, a conexão fica em estado desconhecido. Ela deve ser marcada como quebrada, e as próximas operações devem falhar com erro explícito, em vez de ler respostas de outra query. Recuperação e cancelamento pertencem ao Milestone 07;
* `execute` devolve o número de linhas de `CommandComplete`; comandos sem contagem devolvem `0`;
* `NoticeResponse` não interrompe a execução e é ignorado neste milestone, com a decisão documentada.

Cache de prepared statements pertence ao Milestone 07.

---

# 10. Formato dos Dados

Neste milestone, parâmetros e resultados usam o formato texto do PostgreSQL.

Regras:

* parâmetros são enviados com OID `0` (não especificado), e o servidor infere o tipo pelo contexto da query;
* `NULL` é enviado com tamanho `-1`;
* o valor texto de cada parâmetro segue a representação de entrada do PostgreSQL para o tipo;
* nenhum valor é interpolado no SQL.

O formato binário e a declaração dos tipos de parâmetro no `Parse` são otimizações que dependem dos metadados de tipo do Milestone 06. Documente a decisão e suas limitações (por exemplo, `SELECT $1` sem contexto é inferido como `text`).

---

# 11. Row e Decodificação

Introduza:

* `Row`, com acesso por índice e por nome de coluna;
* a descrição das colunas (nome e OID do tipo), compartilhada entre as linhas de um resultado;
* um trait de decodificação para os tipos suportados.

Tipos mínimos:

```text
bool      boolean
i16       smallint
i32       integer
i64       bigint
f32       real
f64       double precision
String    text, varchar, char, name
Vec<u8>   bytea
Option<T> NULL de qualquer um dos anteriores
```

Regras:

* o decoder não sabe como a query foi construída (arquitetura, seção 30);
* decodificar `NULL` em um tipo não anulável é `DecodeError`, não `panic!`;
* um OID incompatível com o tipo Rust é `DecodeError` com o nome da coluna, o tipo Rust esperado e o OID recebido. Não há conversão implícita entre tipos (por exemplo, `integer` não decodifica em `i64`);
* um índice inexistente ou um nome de coluna inexistente é `DecodeError`.

---

# 12. SQL Bruto

Implemente o escape hatch da arquitetura (seção 21):

```rust
let query = db.raw("SELECT id FROM users WHERE email = $1")
    .bind("john@example.com");

let rows = conn.query(&query.to_sql()).await?;
```

Regras:

* `RawSql` é um tipo distinto de `Identifier` e de parâmetro;
* os bindings continuam sendo parâmetros, na ordem de `bind`;
* o SQL bruto produz o mesmo `CompiledQuery`, de forma que a conexão não distingue SQL bruto de SQL compilado.

---

# 13. Erros

Cada camada é dona de seus erros (arquitetura, seção 41):

```text
ConnectionError   I/O, configuração, autenticação, conexão quebrada
ProtocolError     mensagens inválidas ou inesperadas
DatabaseError     ErrorResponse do servidor
DecodeError       conversão de valores
```

`DatabaseError` preserva:

```text
severity, SQLSTATE, message, detail, hint, position,
schema, table, column, data type, constraint
```

Ofereça um erro público (`Error`) que componha os anteriores e também `CompileError`, para que o usuário possa usar `?`, sem perder a estrutura de cada um.

Erros nunca contêm valores de parâmetros nem a senha.

---

# 14. Testes de Integração

Os testes que precisam de PostgreSQL:

* ficam em `tests/` e são marcados com `#[ignore = "requires PostgreSQL"]`;
* leem a URL de `ELEPHANT_TEST_DATABASE_URL`;
* usam tabelas temporárias (`CREATE TEMP TABLE`) ou nomes únicos, sem depender de ordem de execução e podendo rodar em paralelo.

Forneça uma forma reproduzível de subir o banco de teste, documentada em `docs/development.md`:

* um script que cria uma instância PostgreSQL isolada e temporária com `initdb`, em uma porta própria, com `pg_hba.conf` exigindo `scram-sha-256` para que a autenticação seja de fato exercitada;
* ou um container Docker equivalente.

`cargo test` sem banco precisa continuar passando.

---

# 15. Testing Requirements

Testes sem rede:

* codificação de cada mensagem de frontend;
* decodificação de cada mensagem de backend;
* mensagens truncadas, tamanhos inválidos e tipos desconhecidos;
* parsing de connection string, incluindo percent-encoding, valores padrão e erros;
* senha ausente em `Debug`;
* SCRAM com o vetor de teste da RFC 7677, incluindo a verificação da assinatura do servidor;
* rejeição de assinatura de servidor inválida e de nonce de servidor inválido;
* MD5;
* Base64, se implementado internamente;
* decodificação de cada tipo suportado, incluindo `NULL` e OID incompatível;
* SQL bruto preservando a ordem dos bindings.

Testes com PostgreSQL:

* conexão com SCRAM-SHA-256;
* senha errada gera `DatabaseError` com SQLSTATE `28P01`, sem a senha na mensagem;
* `SELECT` compilado pelo Query Builder, com parâmetros, devolvendo `Row`;
* round-trip de cada tipo suportado, incluindo `NULL`;
* `execute` com contagem de linhas;
* violação de constraint gera `DatabaseError` com SQLSTATE e nome da constraint;
* a conexão continua utilizável depois de um erro;
* valores com aparência de SQL são tratados literalmente;
* subquery com parâmetros executada corretamente;
* SQL bruto com bindings.

---

# 16. Out of Scope

Não implemente:

* resultados tipados a partir da projeção e `all`/`one`/`optional` (Milestone 04);
* pool de conexões e transações (Milestone 04);
* TLS e `SCRAM-SHA-256-PLUS` (Milestone 07);
* cache de prepared statements, cancelamento e timeouts (Milestone 07);
* formato binário (Milestone 07, após os metadados de tipo do Milestone 06);
* `COPY`, `LISTEN`/`NOTIFY` (Milestone 08);
* Unix domain sockets;
* tracing.

---

# 17. Acceptance Criteria

## Camadas

* [x] O transporte TCP não conhece SQL nem protocolo.
* [x] O protocolo não depende de Query Builder, Schema, AST ou modelos.
* [x] O protocolo é testável sem rede.
* [x] A conexão recebe `CompiledQuery` e não conhece o Query Builder.
* [x] O decoder não sabe como a query foi construída.

## Conexão

* [x] Connection strings URI e `ConnectOptions` são suportadas.
* [x] Pedidos de TLS nunca resultam em conexão sem TLS.
* [x] A senha nunca aparece em `Debug`, `Display` ou erros.
* [x] Autenticação trust, cleartext, MD5 e SCRAM-SHA-256 é suportada.
* [x] A assinatura SCRAM do servidor é verificada.
* [x] Métodos não suportados geram erro explícito.

## Execução

* [x] `query` devolve linhas e `execute` devolve a contagem.
* [x] A conexão se recupera após erros do servidor.
* [x] Uma conexão interrompida no meio de uma troca é marcada como quebrada.
* [x] SQL bruto com bindings funciona.

## Decodificação

* [x] Os tipos mínimos e `Option<T>` são decodificados.
* [x] `NULL` em tipo não anulável é `DecodeError`.
* [x] OID incompatível é `DecodeError` com contexto.

## Erros

* [x] Cada camada tem seu tipo de erro.
* [x] `DatabaseError` preserva os campos do servidor.
* [x] Erros não expõem valores de parâmetros nem a senha.

## Dependências

* [x] Cada dependência foi avaliada e justificada.
* [x] Nenhum crate de protocolo PostgreSQL foi adicionado.

## Testes e Qualidade

* [x] Os testes sem rede exigidos existem.
* [x] Os testes de integração exigidos existem e passam contra PostgreSQL.
* [x] A forma de subir o banco de teste está documentada.
* [x] `cargo test` passa sem PostgreSQL.
* [x] `cargo fmt --check` passa.
* [x] `cargo clippy --all-targets --all-features -- -D warnings` passa.

---

# 18. Definition of Done

O milestone está completo quando, contra um PostgreSQL real que exige SCRAM-SHA-256, o Elephant:

1. conecta com usuário e senha;
2. executa a query da Definition of Done do Milestone 02, compilada pelo Query Builder, e devolve as linhas esperadas;
3. devolve um `DatabaseError` estruturado para uma violação de constraint;
4. continua usando a mesma conexão depois desse erro.

Os seguintes comandos devem passar:

```text
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo test -- --ignored   (com ELEPHANT_TEST_DATABASE_URL definido)
```

Não comece o Milestone 04 automaticamente.
