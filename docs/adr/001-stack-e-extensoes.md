# ADR 001 — Stack, fila e extensão

Fixamos Laravel Rust 0.3.0 com Rust 1.99.1 para a aplicação e integração com Axum. O bootstrap e a rota `/up` vêm do Laravel Rust. As rotas do portal, SSE e MCP usam Axum e Tokio. As transações de agendamento e consulta usam SQLx, incluindo locks PostgreSQL, recuperação por lease e fencing. Essa escolha permite manter revisão, claim e evento no mesmo banco. Redis participa da prontidão e permanece disponível para sinais futuros. [Laravel Rust](https://laravel.com/rust/docs).

Os perfis Dev e QA processam receitas declarativas. A ativação em Comercial publica um wrapper React criado pelo template confiável. Compras usa um manifesto versionado. Esse desenho preserva uma política de publicação verificável por igualdade de conteúdo. Uma versão com geração livre de arquivos, terminal, sandbox por job e componentes React gerados livremente exige outro executor, política de revisão e testes de isolamento. O verificador isolado deste MVP exercita as fronteiras do catálogo.

A transição real usa polling, o SHA do head como condição do merge e confirma o CI após push. Uma mudança da main que invalida a base bloqueia a publicação até intervenção humana. Os workers não executam rebases ou alterações de regras automaticamente.
