# Milestone 07 — TLS & Robustness

## Status

Complete

## Target Version

`0.0.8`

## Goal

Tornar o driver dos milestones 03 e 04 adequado para produção: TLS, channel binding, prepared statements, formato binário, cancelamento, timeouts, notices e observabilidade.

Ao final deste milestone, uma aplicação deve conseguir se conectar com:

```text
postgres://app:secret@db.internal/app?sslmode=verify-full
```

e executar queries com statements preparados em cache, cancelamento e timeouts.

---

# 1. Required Reading

Antes de implementar, siga `AGENTS.md`.

Leia:

1. `docs/architecture.md`, em especial as seções 26, 27, 40 e 41
2. `docs/development.md`
3. os milestones 03, 04 e 06 e suas implementações
4. a documentação do PostgreSQL sobre SSL, cancelamento de queries e o protocolo estendido

---

# 2. Scope

Este milestone inclui:

* TLS;
* `SCRAM-SHA-256-PLUS` (channel binding);
* cache de prepared statements por conexão;
* formato binário e tipos de parâmetro declarados no `Parse`;
* cancelamento de queries;
* recuperação de conexões interrompidas;
* timeouts;
* tratamento de `NoticeResponse` e parâmetros de sessão;
* observabilidade opcional com `tracing`.

---

# 3. TLS

Suporte TLS conforme o fluxo `SSLRequest` do PostgreSQL.

Modos (`sslmode`):

```text
disable      nunca usa TLS
prefer       tenta TLS e aceita conexão sem TLS se o servidor recusar
require      exige TLS, sem verificar o certificado
verify-ca    exige TLS e verifica a cadeia
verify-full  exige TLS, verifica a cadeia e o nome do host
```

Regras:

* o padrão deve ser seguro e documentado. Avalie `prefer` (compatível com libpq) contra `verify-full` e justifique a escolha;
* certificados raiz customizados (`sslrootcert`) são suportados;
* certificado de cliente (`sslcert`, `sslkey`) é suportado;
* a negociação direta de TLS do PostgreSQL 17 (`sslnegotiation=direct`) é opcional.

TLS fica atrás de uma feature opcional `tls`, desligada por padrão (arquitetura, seção 27). Sem a feature, o Elephant não tem dependência de TLS, e pedidos de TLS continuam sendo recusados com erro explícito. Com a feature, as dependências esperadas são `rustls` e `tokio-rustls`, com provedor de criptografia e certificados raiz avaliados conforme `docs/development.md`.

A camada de protocolo não muda para suportar TLS. Apenas o transporte muda. Este é o momento de introduzir a abstração de transporte (TCP ou TLS), adiada no Milestone 03 por falta de uma segunda implementação.

---

# 4. Channel Binding

Com TLS ativo, suporte `SCRAM-SHA-256-PLUS` usando `tls-server-end-point`.

Suporte `channel_binding=disable|prefer|require`. Com `require`, uma conexão que não puder usar channel binding falha.

---

# 5. Prepared Statements

Adicione um cache de prepared statements por conexão:

* a chave é o texto SQL junto com os tipos dos parâmetros;
* o cache tem limite de tamanho, com descarte e `Close` dos statements removidos;
* o cache pode ser desativado, para compatibilidade com PgBouncer em modo transaction;
* um erro `26000` (statement inexistente) ou `0A000` ("cached plan must not change result type") remove a entrada do cache e informa o erro com clareza.

---

# 6. Formato Binário e Tipos de Parâmetro

Com os metadados de tipo do Milestone 06:

* declare o OID de cada parâmetro no `Parse` sempre que o tipo for conhecido, para que o servidor não infira tipos de forma inesperada;
* use o formato binário para os tipos em que ele é mais preciso ou mais eficiente, decidindo por tipo e documentando;
* se `Value` não carregar informação suficiente para escolher o OID, estenda-o de forma mínima (por exemplo, distinguir `int2`, `int4` e `int8`).

A mudança de formato não pode alterar os resultados observados pelos testes de integração existentes.

---

# 7. Cancelamento e Recuperação

Suporte:

* cancelamento de uma query em execução via `CancelRequest`, usando o `BackendKeyData`;
* quando o future de execução é descartado, a conexão é recuperada (lendo até `ReadyForQuery`, com cancelamento se necessário) ou descartada pelo pool, substituindo a simples marcação de conexão quebrada do Milestone 03;
* uma conexão nunca entrega a uma query as respostas de outra.

---

# 8. Timeouts

Suporte:

* timeout de conexão;
* timeout de statement do lado do cliente, que cancela a query no servidor;
* `statement_timeout` e outros parâmetros de sessão definidos na conexão.

---

# 9. Notices e Parâmetros de Sessão

* `NoticeResponse` não interrompe a execução. Avisos podem ser observados (via `tracing` ou um callback), e a decisão é documentada;
* `ParameterStatus` atualiza o estado da sessão (`server_version`, `TimeZone` e outros);
* parâmetros de sessão podem ser definidos na conexão (`application_name`, `search_path`, `statement_timeout`).

---

# 10. Observabilidade

Adicione uma feature opcional `tracing` (arquitetura, seção 40) com spans em:

* aquisição de conexão;
* execução de query (com o SQL, sem os valores dos parâmetros);
* comunicação de protocolo, em nível `trace`;
* decodificação de linhas.

Regras:

* o Elephant funciona sem `tracing` configurado;
* valores de parâmetros nunca são registrados automaticamente;
* a observabilidade inspeciona as fronteiras entre camadas, sem atravessá-las.

---

# 11. Testing Requirements

Testes sem rede:

* parsing de `sslmode` e `channel_binding`;
* política do cache de statements;
* codificação e decodificação binária de cada tipo.

Testes com PostgreSQL (`#[ignore]`):

* conexão TLS com `require` e com `verify-full` usando um certificado de teste;
* `require` falhando contra um servidor sem TLS;
* SCRAM-SHA-256-PLUS;
* cache de statements reutilizando o `Parse`, e cache desativado;
* invalidação de cache após `ALTER TABLE` que muda o tipo do resultado;
* cancelamento de um `pg_sleep` longo;
* future de execução descartado, seguido de uma nova query na mesma conexão;
* timeout de statement;
* round-trip binário de todos os tipos suportados.

O script de banco de teste do Milestone 03 deve ganhar uma opção para subir o servidor com TLS e certificados de teste.

---

# 12. Out of Scope

Não implemente:

* GSSAPI e Kerberos;
* protocolo de replicação;
* réplicas de leitura e balanceamento;
* métricas próprias (além de `tracing`).

---

# 13. Acceptance Criteria

## TLS

* [x] Os cinco modos de `sslmode` funcionam.
* [x] O padrão foi escolhido e justificado.
* [x] Certificado raiz e certificado de cliente customizados são suportados.
* [x] `SCRAM-SHA-256-PLUS` funciona.
* [x] O protocolo não mudou para suportar TLS.

## Robustez

* [x] O cache de prepared statements funciona e pode ser desativado.
* [x] Tipos de parâmetro são declarados e o formato binário é usado onde documentado.
* [x] O cancelamento funciona.
* [x] Descartar um future de execução não corrompe a conexão.
* [x] Os timeouts funcionam.
* [x] Notices e parâmetros de sessão são tratados.

## Observabilidade

* [x] A feature `tracing` existe, é opcional e desligada por padrão.
* [x] O build padrão continua com apenas `tokio` e `getrandom` como dependências.
* [x] Valores de parâmetros nunca são registrados.

## Testes e Qualidade

* [x] Os testes exigidos existem e passam.
* [x] Cada dependência nova foi avaliada e justificada.
* [x] `cargo test` passa sem PostgreSQL.
* [x] `cargo fmt --check` passa.
* [x] `cargo clippy --all-targets --all-features -- -D warnings` passa.

---

# 14. Definition of Done

O milestone está completo quando, contra um PostgreSQL com TLS `verify-full` e SCRAM-SHA-256-PLUS:

1. toda a suíte de integração dos milestones anteriores passa;
2. uma query longa é cancelada por timeout e a conexão continua utilizável;
3. queries repetidas reutilizam statements preparados.

Os seguintes comandos devem passar:

```text
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo test --all-features -- --ignored   (com o ambiente de teste configurado)
```

Não comece o Milestone 08 automaticamente.

---

# 15. Decisões

* **sslmode padrão `prefer`**, como no libpq: servidores existentes continuam funcionando e o tráfego é cifrado quando possível. Não verifica o servidor; produção deve usar `verify-full`. Documentado em `SslMode`.
* **TLS com rustls + ring** (feature `tls`, desligada por padrão): `rustls`, `tokio-rustls`, `webpki-roots` (raízes Mozilla quando não há `sslrootcert`) e `ring` (SHA-384/512 do channel binding; já vem com o provedor). O `ring` foi preferido ao `aws-lc-rs` por compilar só com um compilador C; o rustls o marca como obsoleto por não ter troca de chaves pós-quântica, o que fica registrado no código.
* `require` com `sslrootcert` verifica a cadeia, como no libpq. `require` aceita qualquer certificado, mas verifica as assinaturas do handshake.
* O protocolo só ganhou os codificadores de `SSLRequest` e `CancelRequest` (mensagens do próprio protocolo); o tratamento das mensagens não mudou. O transporte (TCP ou TLS) é a única camada que conhece TLS.
* **Channel binding** `tls-server-end-point` com o hash do algoritmo de assinatura do certificado (parser DER mínimo); certificados sem hash único (PSS, Ed25519) não fazem binding.
* **Formato binário** para `bool`, `int2/4/8`, `float4/8` e `bytea`, com OID declarado; texto e NULL vão com OID 0 para que o servidor infira o tipo. Resultados são pedidos todos em binário. `Value::Int`/`Float` viraram `Int2/Int4/Int8` e `Float4/Float8`.
* **Cache de statements** LRU por conexão (padrão 100, `0` desativa); entrada só é gravada após `ParseComplete`; `26000`/`0A000` removem a entrada e o erro é devolvido sem nova tentativa automática.
* **Recuperação**: leitura cancel-safe com buffer próprio. Future descartado esperando o servidor deixa a conexão `Busy`; a próxima operação lê até `ReadyForQuery`, cancelando após 100 ms. Descartado durante a escrita, a conexão fica quebrada e o pool a descarta. O cancelamento espera o servidor fechar o socket, para que o sinal nunca atinja o statement seguinte.
* **Timeout de statement no cliente** cancela no servidor e devolve `StatementTimeout`; a conexão continua utilizável.
* **Notices** vão para o `tracing` (feature `tracing`), com nível conforme a severidade; não há callback.
